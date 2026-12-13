use super::*;

/// sync: 将所有文件系统缓存同步到磁盘
pub fn sys_sync() -> isize {
    crate::mm::mmap::sync_shared_page_cache();
    0
}
