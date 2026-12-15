use super::*;

// 回写内存映射区域到文件
// 目前的实现回写的包括非共享页缓存
pub fn sys_msync(_addr: usize, _len: usize, _flags: u32) -> isize {
    crate::fs::sync_shared_page_cache().map_or_else(|e| e.as_isize(), |_| 0)
}
