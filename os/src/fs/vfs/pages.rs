use crate::fs::PageCache;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;

pub trait InodePages {
    /// 可写共享映射允许分配文件块。
    fn get_shared_page(&self, _page: usize) -> Result<Arc<PageCache>, Errno> {
        Err(Errno::ENODEV)
    }

    /// 只读查找不分配文件块。仅稀疏空洞返回 Ok(None)。
    fn get_file_page(&self, _page: usize) -> Result<Option<Arc<PageCache>>, Errno> {
        Err(Errno::ENODEV)
    }
}
