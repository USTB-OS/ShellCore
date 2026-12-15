use super::{
    cache::{get_block_cache, get_data_block_cache},
    BLOCK_SZ,
};
use crate::errno::Errno;
use alloc::sync::Arc;
use core::any::Any;

/// 驱动仅实现整块 I/O，缓存策略由上层统一管理。
pub trait BlockDevice: Send + Sync + Any {
    fn raw_read_block(&self, block_id: usize, buf: &mut [u8]) -> Result<(), Errno>;
    fn raw_write_block(&self, block_id: usize, buf: &[u8]) -> Result<(), Errno>;
}

impl dyn BlockDevice {
    // 这里函数名是否有"data"只影响缓存策略
    pub fn read_block(self: &Arc<Self>, block_id: usize, buf: &mut [u8]) {
        let cache = get_block_cache(block_id, self.clone());
        let block = cache.lock();
        let block_data: &[u8; BLOCK_SZ] = block.get_ref(0);
        let len = buf.len();
        buf.copy_from_slice(&block_data[..len]);
    }
    pub fn write_block(self: &Arc<Self>, block_id: usize, buf: &[u8]) {
        let cache = get_block_cache(block_id, self.clone());
        let len = buf.len();
        cache.lock().modify(0, |block_data: &mut [u8; BLOCK_SZ]| {
            block_data[..len].copy_from_slice(buf);
        });
    }
    pub fn write_data_block(self: &Arc<Self>, block_id: usize, buf: &[u8]) {
        let cache = get_data_block_cache(block_id, self.clone());
        let len = buf.len();
        cache.lock().modify(0, |block_data: &mut [u8; BLOCK_SZ]| {
            block_data[..len].copy_from_slice(buf);
        });
    }
}
