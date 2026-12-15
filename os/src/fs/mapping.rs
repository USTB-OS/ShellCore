//! 文件映射的后端。映射独立持有 inode，关闭 fd 后仍可缺页和写回。
use super::{File, VfsInode};
use crate::mm::FrameTracker;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;

#[derive(Clone)]
pub(crate) struct FileMapping {
    inode: Arc<dyn VfsInode>,
    // 打开或附加时取得的权限上限，供后续 mprotect 检查。
    writable: bool,
}

impl FileMapping {
    pub(crate) fn new(inode: Arc<dyn VfsInode>, writable: bool) -> Self {
        Self { inode, writable }
    }

    pub(crate) fn from_file(file: &dyn File) -> Result<Self, Errno> {
        let entry = file.get_dentry().ok_or(Errno::ENODEV)?;
        if entry.inode.get_stat().permissions().mode.is_dir() {
            return Err(Errno::ENODEV);
        }
        Ok(Self::new(entry.inode.clone(), file.writable()))
    }

    pub(crate) fn writable(&self) -> bool {
        self.writable
    }

    pub(crate) fn ino(&self) -> u64 {
        self.inode.ino()
    }

    pub(crate) fn size(&self) -> usize {
        self.inode.get_size()
    }

    pub(crate) fn read_at(&self, offset: usize, dst: &mut [u8]) -> Result<usize, Errno> {
        offset.checked_add(dst.len()).ok_or(Errno::EOVERFLOW)?;
        self.inode.read_at(offset, dst)
    }

    pub(crate) fn shared_frame(&self, page: usize) -> Result<FrameTracker, Errno> {
        let cache = self.inode.get_shared_page(page)?;
        let frame = cache.lock().frame.clone();
        Ok(frame)
    }

    /// 只读查询，稀疏空洞由缺页处理分配私有零页。
    pub(crate) fn file_frame(&self, page: usize) -> Result<Option<FrameTracker>, Errno> {
        Ok(self
            .inode
            .get_file_page(page)?
            .map(|cache| cache.lock().frame.clone()))
    }

    pub(crate) fn write_back(&self, page: usize) {
        self.inode.write_back_page(page);
    }
}
