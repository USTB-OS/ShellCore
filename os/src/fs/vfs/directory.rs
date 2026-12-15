use super::VfsInode;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;

pub trait InodeDirectory {
    /// 只有 ENOENT 可以写入负目录项缓存。
    fn find(&self, _name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        Err(Errno::ENOTDIR)
    }
    fn cache_lookup_results(&self) -> bool {
        true
    }
    fn create_file(&self, _name: &str, _mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        Err(Errno::EROFS)
    }
    fn create_dir(&self, _name: &str, _mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        Err(Errno::EROFS)
    }
    fn create_symlink(&self, name: &str, target: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        let inode = self.create_file(name, 0o120777)?;
        let err = match inode.write_at(0, target.as_bytes()) {
            Ok(n) if n == target.len() => return Ok(inode),
            Ok(_) => Errno::EIO,
            Err(err) => err,
        };
        self.delete_dir_entry(name)?;
        Err(err)
    }
    fn link(&self, _name: &str, _inode: Arc<dyn VfsInode>) -> Result<(), Errno> {
        Err(Errno::EOPNOTSUPP)
    }
    /// 持有父目录命名空间锁时返回实际删除的 inode 编号。
    fn delete_dir_entry(&self, _name: &str) -> Result<u64, Errno> {
        Err(Errno::EROFS)
    }
    fn directory_is_empty(&self) -> Result<bool, Errno> {
        Err(Errno::ENOTDIR)
    }
    fn directory_unlinked(&self) {}
    fn getdents(&self, _offset: &mut usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::ENOTDIR)
    }
    fn rename_dir_entry(
        &self,
        _old_name: &str,
        _new_parent: &Arc<dyn VfsInode>,
        _new_name: &str,
        _no_replace: bool,
    ) -> Result<(), Errno> {
        Err(Errno::EXDEV)
    }
}
