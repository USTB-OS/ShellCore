use super::*;

/// sync: 将所有文件系统缓存同步到磁盘
pub fn sys_sync() -> isize {
    if let Err(e) = crate::fs::sync_shared_page_cache() { error!("sync: {:?}",e); }
    0
}
