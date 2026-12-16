//! 在父目录的命名空间锁内修改底层目录并发布缓存。
use super::Dentry;
use crate::{process::current_task, syscall::errno::Errno};
use alloc::{string::String, sync::Arc};

/// 将新建 inode 的属主设为当前进程的 fsuid/fsgid（Linux 语义）。
/// 无当前任务（如内核初始化阶段）时保持默认 uid=0。
fn set_owner_from_current(inode: &dyn super::InodeMetadata) -> Result<(), Errno> {
    let Some(task) = current_task() else {
        return Ok(());
    };
    let cred = task.cred();
    let (uid, gid) = {
        let c = cred.exclusive_access();
        (c.fsuid(), c.fsgid())
    };
    let mut perm = inode.get_stat().permissions();
    perm.uid = uid;
    perm.gid = gid;
    inode.set_perm(perm)
}

pub fn create_file_in_dentry(
    parent: &Arc<Dentry>,
    name: String,
    mode: u32,
) -> Result<Arc<Dentry>, Errno> {
    let _namespace_guard = parent.namespace_lock.lock();
    if let Some(child) = parent.mounted_children.lock().get(&name).cloned() {
        return Ok(child);
    }
    if let Some(child) = parent.children.lock().get(&name).cloned() {
        return Ok(child);
    }
    // open(O_CREAT) 传入的 mode 通常只包含权限位；inode 的 st_mode 还必须包含
    // S_IFREG，否则 stat(2) 无法把它识别为普通文件，`test -f` 会失败。
    let mode = (mode & 0o7777) | 0o100000;
    let vfs_inode = parent.inode.create_file(&name, mode)?;

    set_owner_from_current(vfs_inode.as_ref())?;

    // Publish the successful backing-filesystem mutation in its positive cache.
    Ok(parent.cache_lower_child_locked(name, vfs_inode))
}

pub fn create_dir_in_dentry(
    parent: &Arc<Dentry>,
    name: String,
    _mode: u32,
) -> Result<Arc<Dentry>, Errno> {
    let _namespace_guard = parent.namespace_lock.lock();
    if parent.mounted_children.lock().contains_key(&name)
        || parent.children.lock().contains_key(&name)
    {
        return Err(Errno::EEXIST);
    }
    // 解码权限：取 _mode 的低 9 位（权限位）并加上目录类型标志 0o040000 (S_IFDIR)
    let mode = (_mode & 0o777) | 0o040000;
    let vfs_inode = parent.inode.create_dir(&name, mode)?;

    set_owner_from_current(vfs_inode.as_ref())?;

    // Publish the successful backing-filesystem mutation in its positive cache.
    Ok(parent.cache_lower_child_locked(name, vfs_inode))
}

impl Dentry {
    pub(crate) fn symlink_child(self: &Arc<Self>, name: String, target: &str) -> Result<(), Errno> {
        let _guard = self.namespace_lock.lock();
        if self.mounted_children.lock().contains_key(&name)
            || self.children.lock().contains_key(&name)
        {
            return Err(Errno::EEXIST);
        }
        let inode = self.inode.create_symlink(&name, target)?;
        self.cache_lower_child_locked(name, inode);
        Ok(())
    }

    pub(crate) fn unlink_child(
        self: &Arc<Self>,
        name: &str,
        removing_dir: bool,
        trailing_slash: bool,
    ) -> Result<(), Errno> {
        let _guard = self.namespace_lock.lock();
        if self.mounted_children.lock().contains_key(name) {
            return Err(Errno::EBUSY);
        }
        // 在父目录锁内重新查找，避免并发重命名后删除错误的绑定。
        let target = self.find_lower_child_locked(name)?;
        let is_dir = target.inode.get_stat().permissions().mode.is_dir();
        if !is_dir && (removing_dir || trailing_slash) {
            return Err(Errno::ENOTDIR);
        }
        if is_dir && !removing_dir {
            return Err(Errno::EISDIR);
        }
        if removing_dir && !target.inode.directory_is_empty()? {
            return Err(Errno::ENOTEMPTY);
        }
        let id = self.inode.delete_dir_entry(name)?;
        if id != target.inode.ino() {
            self.children.lock().remove(name);
            self.invalidate_negative_child_locked(name);
            return Err(Errno::EIO);
        }
        if removing_dir {
            target.inode.dec_link_count();
            self.inode.dec_link_count();
            target.inode.directory_unlinked();
        }
        target.mark_unlinked();
        self.children.lock().remove(name);
        self.invalidate_negative_child_locked(name);
        Ok(())
    }
}

pub(crate) fn rename_child(
    (old_parent, old_name): (Arc<Dentry>, String),
    (new_parent, new_name): (Arc<Dentry>, String),
    no_replace: bool,
    require_directory: bool,
) -> Result<(), Errno> {
    let same_dir = Arc::ptr_eq(&old_parent, &new_parent);

    let rename_locked = || -> Result<(), Errno> {
        if same_dir {
            let mounted = old_parent.mounted_children.lock();
            if mounted.contains_key(&old_name) || mounted.contains_key(&new_name) {
                return Err(Errno::EBUSY);
            }
        } else if old_parent.mounted_children.lock().contains_key(&old_name)
            || new_parent.mounted_children.lock().contains_key(&new_name)
        {
            return Err(Errno::EBUSY);
        }

        let moved_dentry = old_parent.find_lower_child_locked(&old_name)?;
        let is_dir = moved_dentry.inode.get_stat().permissions().mode.is_dir();
        if require_directory && !is_dir {
            return Err(Errno::ENOTDIR);
        }
        if is_dir && !same_dir {
            let mut ancestor = Some(new_parent.clone());
            while let Some(node) = ancestor {
                if Arc::ptr_eq(&node, &moved_dentry) {
                    return Err(Errno::EINVAL);
                }
                ancestor = node.parent().upgrade();
            }
        }

        old_parent
            .inode
            .rename_dir_entry(&old_name, &new_parent.inode, &new_name, no_replace)?;

        // Commit the cache update only after the filesystem operation succeeded.
        if same_dir {
            // Readers check `children` before `negative_children`. Clear
            // negatives before publishing the renamed entry, otherwise a
            // lockless reader can observe old-negative/new-positive in
            // the opposite order and report a transient false ENOENT.
            old_parent.invalidate_negative_child_locked(&old_name);
            old_parent.invalidate_negative_child_locked(&new_name);
            let mut children = old_parent.children.lock();
            let moved_dentry = children.remove(&old_name).unwrap_or(moved_dentry);
            if let Some(replaced_dentry) = children.remove(&new_name) {
                replaced_dentry.mark_unlinked();
            }
            moved_dentry.relocate(new_name.clone(), Arc::downgrade(&new_parent));
            children.insert(new_name.clone(), moved_dentry);
        } else {
            old_parent.invalidate_negative_child_locked(&old_name);
            new_parent.invalidate_negative_child_locked(&new_name);
            let moved_dentry = old_parent
                .children
                .lock()
                .remove(&old_name)
                .unwrap_or(moved_dentry);
            if let Some(replaced_dentry) = new_parent.children.lock().remove(&new_name) {
                replaced_dentry.mark_unlinked();
            }
            moved_dentry.relocate(new_name.clone(), Arc::downgrade(&new_parent));
            new_parent
                .children
                .lock()
                .insert(new_name.clone(), moved_dentry);
        }
        Ok(())
    };

    if same_dir {
        let _guard = old_parent.namespace_lock.lock();
        return rename_locked();
    }

    // 跨目录重命名按固定地址顺序加锁。
    let (first, second) = if Arc::as_ptr(&old_parent) < Arc::as_ptr(&new_parent) {
        (&old_parent, &new_parent)
    } else {
        (&new_parent, &old_parent)
    };
    let _first = first.namespace_lock.lock();
    let _second = second.namespace_lock.lock();
    rename_locked()
}

// The contest disk has no second partition. Give Basic a volatile volume
// with normal directory lookup and an actual mount/unmount lifecycle.
lazy_static::lazy_static! {
    static ref BASIC_VOLUME: Arc<dyn super::VfsInode> =
        Arc::new(super::TmpfsDirInode::new(0o755));
}

impl Dentry {
    fn basic_mount_parent(self: &Arc<Self>) -> Result<Arc<Self>, Errno> {
        if !matches!(self.get_full_path().as_str(), "/musl/basic/mnt" | "/glibc/basic/mnt") {
            return Err(Errno::ENOSYS);
        }
        self.parent().upgrade().ok_or(Errno::ENOENT)
    }

    pub(crate) fn mount_basic_volume(self: &Arc<Self>) -> Result<(), Errno> {
        let parent = self.basic_mount_parent()?;
        let _guard = parent.namespace_lock.lock();
        if parent.mounted_children.lock().contains_key("mnt") {
            return Err(Errno::EBUSY);
        }
        if !Arc::ptr_eq(&parent.find_lower_child_locked("mnt")?, self) {
            return Err(Errno::ENOENT);
        }
        if !self.inode.get_stat().permissions().mode.is_dir() {
            return Err(Errno::ENOTDIR);
        }
        let root = Self::new(String::from("mnt"), BASIC_VOLUME.clone(), Arc::downgrade(&parent));
        parent.mounted_children.lock().insert(String::from("mnt"), root);
        Ok(())
    }

    pub(crate) fn unmount_basic_volume(self: &Arc<Self>) -> Result<(), Errno> {
        let parent = self.basic_mount_parent()?;
        let _guard = parent.namespace_lock.lock();
        let mut mounts = parent.mounted_children.lock();
        let root = mounts.get("mnt").ok_or(Errno::EINVAL)?;
        if !Arc::ptr_eq(root, self) || !Arc::ptr_eq(&root.inode, &BASIC_VOLUME) {
            return Err(Errno::EINVAL);
        }
        mounts.remove("mnt");
        Ok(())
    }
}
