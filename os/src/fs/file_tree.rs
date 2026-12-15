use super::VfsInode;
use crate::syscall::errno::Errno;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use core::sync::atomic::{AtomicBool, Ordering};
use lazy_static::*;
use spin::Mutex;

use crate::drivers::block::BLOCK_DEVICE;

const NEGATIVE_DENTRY_LIMIT: usize = 256;

pub struct Dentry {
    pub inode: Arc<dyn VfsInode>,
    location: Mutex<DentryLocation>,
    /// POSIX 记录锁表；同一 dentry（同一文件）的所有打开者共享
    pub file_locks: Mutex<alloc::vec::Vec<super::FileLock>>,
    /// 对当前目录的操作（如插入、删除、查找）都应加此锁
    /// 保证不发生数据竞争
    pub(super) namespace_lock: Mutex<()>,
    /// 子目录（文件）正缓存
    ///
    /// 目标文件系统的子目录和文件的缓存，
    /// 它们是从 backing filesystem 查找的结果。
    pub(super) children: Mutex<BTreeMap<String, Arc<Dentry>>>,
    /// 挂载子目录
    ///
    /// 被挂载到当前目录的子目录和文件的缓存，
    /// 它们是 overlay filesystem 的结果。
    pub(super) mounted_children: Mutex<BTreeMap<String, Arc<Dentry>>>,
    /// 子目录负缓存
    ///
    /// 这些名字在 backing filesystem 中不存在，查找失败时插入到这。
    /// 新增的子目录或文件会清除对应的负缓存，并添加到正缓存中。
    negative_children: Mutex<BTreeMap<String, ()>>,
    /// 记录当前 inode 已经不再被任何父目录引用
    ///
    /// 当 inode 被 unlink 后，dentry 仍然可能被其他地方引用（如打开的文件描述符），
    /// 但它已经不再属于任何目录树的一部分了。
    unlinked: AtomicBool,
}

struct DentryLocation {
    name: String,
    parent: Weak<Dentry>,
}

impl Dentry {
    pub fn new(name: String, inode: Arc<dyn VfsInode>, parent: Weak<Dentry>) -> Arc<Self> {
        Arc::new(Self {
            inode,
            location: Mutex::new(DentryLocation { name, parent }),
            file_locks: Mutex::new(alloc::vec::Vec::new()),
            namespace_lock: Mutex::new(()),
            children: Mutex::new(BTreeMap::new()),
            mounted_children: Mutex::new(BTreeMap::new()),
            negative_children: Mutex::new(BTreeMap::new()),
            unlinked: AtomicBool::new(false),
        })
    }

    pub fn name(&self) -> String {
        self.location.lock().name.clone()
    }

    pub fn parent(&self) -> Weak<Dentry> {
        self.location.lock().parent.clone()
    }

    pub(super) fn relocate(&self, name: String, parent: Weak<Dentry>) {
        let mut location = self.location.lock();
        location.name = name;
        location.parent = parent;
    }
    /// Publish a successful backing-filesystem mutation while the caller holds
    /// `namespace_lock`. This is deliberately private: kernel-created pseudo
    /// files and mounted filesystems must use `mount_child`.
    pub(super) fn cache_lower_child_locked(
        self: &Arc<Self>,
        name: String,
        inode: Arc<dyn VfsInode>,
    ) -> Arc<Self> {
        self.negative_children.lock().remove(&name);
        let mut children = self.children.lock();
        if let Some(child) = children.get(&name) {
            return child.clone();
        }

        let new_child = Self::new(
            name.clone(),
            inode,
            Arc::downgrade(self), // 使用 Weak 防止循环引用
        );

        children.insert(name, new_child.clone());
        new_child
    }

    /// Install a namespace overlay below this dentry.
    ///
    /// The overlay is intentionally separate from the backing filesystem's
    /// positive and negative caches. `find_child` and `getdents` give it
    /// precedence over a same-named lower entry.
    pub fn mount_child(self: &Arc<Self>, name: String, inode: Arc<dyn VfsInode>) -> Arc<Self> {
        let _namespace_guard = self.namespace_lock.lock();
        self.negative_children.lock().remove(&name);
        let mut mounted_children = self.mounted_children.lock();
        if let Some(child) = mounted_children.get(&name) {
            return child.clone();
        }

        let new_child = Self::new(name.clone(), inode, Arc::downgrade(self));

        mounted_children.insert(name, new_child.clone());
        new_child
    }

    /// Clear an entry from the negative cache while the caller holds
    /// `namespace_lock`.  Namespace mutations outside this module (unlink and
    /// rename) use this after updating their positive dentry cache.
    pub(super) fn invalidate_negative_child_locked(&self, name: &str) {
        self.negative_children.lock().remove(name);
    }

    pub(super) fn mark_unlinked(&self) {
        self.unlinked.store(true, Ordering::Release);
    }

    pub fn is_unlinked(&self) -> bool {
        self.unlinked.load(Ordering::Acquire)
    }

    fn is_negative_cached(&self, name: &str) -> bool {
        self.negative_children.lock().contains_key(name)
    }

    fn remember_negative_locked(&self, name: &str) {
        let mut negatives = self.negative_children.lock();
        if negatives.len() >= NEGATIVE_DENTRY_LIMIT {
            negatives.clear();
        }
        negatives.insert(String::from(name), ());
    }

    /// Resolve a backing-filesystem child while the caller holds this
    /// directory's `namespace_lock`.
    ///
    /// Mount overlays deliberately are not considered here: callers that
    /// mutate a lower directory must reject an overlay before invoking this
    /// helper. Keeping the final-component lookup and mutation under the same
    /// lock prevents an unlink from deleting a name that a concurrent rename
    /// has rebound in the meantime.
    pub(super) fn find_lower_child_locked(
        self: &Arc<Self>,
        name: &str,
    ) -> Result<Arc<Dentry>, Errno> {
        let cacheable = self.inode.cache_lookup_results();
        if cacheable {
            if let Some(child) = self.children.lock().get(name).cloned() {
                return Ok(child);
            }
            if self.is_negative_cached(name) {
                return Err(Errno::ENOENT);
            }
        }

        let vfs_inode = match self.inode.find(name) {
            Ok(inode) => inode,
            Err(err) => {
                if cacheable && err == Errno::ENOENT {
                    self.remember_negative_locked(name);
                }
                return Err(err);
            }
        };
        let new_child = Self::new(String::from(name), vfs_inode, Arc::downgrade(self));
        if cacheable {
            // Readers check positives before negatives. Clear a prior miss
            // before publishing the positive binding.
            self.negative_children.lock().remove(name);
            let mut children = self.children.lock();
            if let Some(child) = children.get(name) {
                return Ok(child.clone());
            }
            children.insert(String::from(name), new_child.clone());
        }
        Ok(new_child)
    }
    /// Snapshot mount names with their dentries. Callers use the name rather
    /// than `Dentry::name()` while enumerating, avoiding a location lock per
    /// directory record.
    pub(super) fn mounted_children_with_names_snapshot(
        self: &Arc<Self>,
    ) -> alloc::vec::Vec<(String, Arc<Dentry>)> {
        self.mounted_children
            .lock()
            .iter()
            .map(|(name, child)| (name.clone(), child.clone()))
            .collect()
    }
    /// 查找子节点（单级）：返回的是 Dentry 包装，以便继续向下查找
    pub fn find_child(self: &Arc<Self>, name: &str) -> Option<Arc<Dentry>> {
        self.lookup_child(name).ok()
    }

    pub(super) fn lookup_child(self: &Arc<Self>, name: &str) -> Result<Arc<Dentry>, Errno> {
        trace!(
            "[kernel] Dentry::find_child: parent={}, name={}",
            self.name(),
            name
        );
        let cacheable = self.inode.cache_lookup_results();
        // 快速路径：缓存命中时只拿各自的 children/mounted_children 锁，
        // 不拿 namespace_lock，避免同一目录下所有路径解析被串行化。
        if let Some(child) = self.mounted_children.lock().get(name).cloned() {
            return Ok(child);
        }
        if cacheable {
            if let Some(child) = self.children.lock().get(name).cloned() {
                return Ok(child);
            }
        }
        if cacheable && self.is_negative_cached(name) {
            return Err(Errno::ENOENT);
        }

        // 慢速路径：拿 namespace_lock 后双检，再落磁盘。
        let _namespace_guard = self.namespace_lock.lock();
        if let Some(child) = self.mounted_children.lock().get(name).cloned() {
            return Ok(child);
        }
        self.find_lower_child_locked(name)
    }

    pub fn get_full_path(self: &Arc<Self>) -> String {
        let mut parts = alloc::vec::Vec::new();
        let mut current = self.clone();

        // 向上回溯直到根目录（根目录的 parent.upgrade() 会返回 None）
        while let Some(parent) = current.parent().upgrade() {
            parts.push(current.name());
            current = parent;
        }

        // 如果 parts 为空，说明当前就是根目录 "/"
        if parts.is_empty() {
            return String::from("/");
        }

        // 将收集到的名字反转并拼接
        let mut full_path = String::new();
        for name in parts.iter().rev() {
            full_path.push('/');
            full_path.push_str(name);
        }
        full_path
    }
}

lazy_static! {
    pub static ref ROOT_DENTRY: Arc<Dentry> = {
        // 用 get_inode() 而不是原地创建，保证经过映射缓存
        let ext4fs = Arc::new(crate::ext4fs::ext4::Ext4FS::open(BLOCK_DEVICE.clone()));
        let vfs_inode = ext4fs.get_inode(2);

        Dentry::new(
            String::from("/"),
            vfs_inode,
            Weak::new(),
        )
    };
}
