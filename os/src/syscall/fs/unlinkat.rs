use super::*;

/// YOUR JOB: Implement unlinkat.
pub fn sys_unlinkat(dirfd: isize, path: *const u8, flags: usize) -> isize {
    // 校验 flags：只允许 0 或 AT_REMOVEDIR
    if flags != 0 && flags != AT_REMOVEDIR {
        return EINVAL.as_isize();
    }
    let mm = current_user_mm();
    let path_str = {
        if let Ok(s) = read_user_string(&mm, path, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    if path_str.len() == 0 {
        return ENOENT.as_isize();
    }
    if path_str.len() > 255 {
        return ENAMETOOLONG.as_isize();
    }
    trace!(
        "kernel:pid[{}] sys_unlinkat dirfd={} path={} flags={:#x}",
        current_task().unwrap().getpid(),
        dirfd,
        path_str,
        flags
    );

    let task = current_task().unwrap();
    let base_dir = if path_str.starts_with('/') {
        ROOT_DENTRY.clone()
    } else if dirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0
            || (dirfd as usize) >= inner.fds.len()
            || inner.fds[dirfd as usize].file.is_none()
        {
            return EBADF.as_isize();
        }
        // 确保 dirfd 指向的是一个目录，否则返回 ENOTDIR
        let file = inner.fds[dirfd as usize].file.as_ref().unwrap().clone();
        if let Some(dentry) = file.get_dentry() {
            if (dentry.inode.get_stat().mode & 0o170000) != 0o040000 {
                return ENOTDIR.as_isize();
            }
            dentry
        } else {
            return ENOTDIR.as_isize();
        }
    };

    // Resolve the parent first. The final component is intentionally looked
    // up only after taking its namespace lock: a concurrent rename may replace
    // the same name between an unlocked lookup and the actual deletion.
    let parent_path_str = parent_path(&path_str);
    let name = file_name(&path_str);
    let parent = match base_dir.find_tree(&parent_path_str, true) {
        Ok(parent) => parent,
        Err(0) => return ELOOP.as_isize(),
        Err(1) => return ENOTDIR.as_isize(),
        Err(_) => return ENOENT.as_isize(),
    };
    // 检查父目录权限：
    // - 写权限(w)：unlink 本质是修改目录条目
    // - 执行权限(x)：必须能 search 进入该目录
    let parent_stat = parent.inode.get_stat();
    let parent_mode = FileMode::from_bits_truncate(parent_stat.mode as u16);
    if !parent_mode.contains(FileMode::U_WRITE) || !parent_mode.contains(FileMode::U_EXECUTE) {
        return EACCES.as_isize();
    }
    let _namespace_guard = parent.namespace_lock.lock();
    // A namespace mount shadows any same-named backing entry. Deleting
    // through the mount point must not leak through to and remove that hidden
    // lower entry.
    if parent.mounted_children.lock().contains_key(&name) {
        return EBUSY.as_isize();
    }

    // This is the current lower binding for `name`, not a dentry observed
    // before acquiring `namespace_lock`. `find_lower_child_locked` also
    // refreshes a missing lower positive cache entry if necessary.
    let Some(target) = parent.find_lower_child_locked(&name) else {
        return ENOENT.as_isize();
    };
    let stat = target.inode.get_stat();
    let is_dir = (stat.mode & 0o040000) != 0;
    let removing_dir = (flags & AT_REMOVEDIR) != 0;
    if is_dir && !removing_dir {
        return EISDIR.as_isize();
    }
    if !is_dir && removing_dir {
        return ENOTDIR.as_isize();
    }
    if removing_dir && !target.inode.directory_is_empty() {
        return ENOTEMPTY.as_isize();
    }

    // 尝试删除
    if let Some(inode_id) = parent.inode.delete_dir_entry(&name) {
        // All kernel namespace mutations of this parent share the lock, so a
        // mismatch signals a lower filesystem operation that bypassed the VFS
        // lock. Do not mark an unrelated cached dentry unlinked.
        if inode_id as u64 != target.inode.ino() {
            error!(
                "kernel:pid[{}] unlink '{}' removed inode {} but resolved inode {}",
                task.getpid(),
                name,
                inode_id,
                target.inode.ino(),
            );
            parent.children.lock().remove(&name);
            parent.invalidate_negative_child_locked(&name);
            return EIO.as_isize();
        }
        if removing_dir {
            // Drop the directory's implicit '.' link and the parent's link
            // contributed by the child's implicit '..'.
            target.inode.dec_link_count();
            parent.inode.dec_link_count();
            target.inode.directory_unlinked();
        }
        target.mark_unlinked();
        parent.children.lock().remove(&name);
        parent.invalidate_negative_child_locked(&name);
        return 0;
    } else {
        // 驱动引起的删除不成功
        error!(
            "kernel:pid[{}] VFS failed to delete '{}'. Underlay FS returned None.",
            task.getpid(),
            name
        );
        return EACCES.as_isize();
    }
}
