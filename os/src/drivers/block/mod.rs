//! 块设备驱动模块

// 传递 arch 中的 block 驱动
pub use crate::arch::drivers::*;

pub mod async_io;
pub mod block_dev;
pub mod cache;

use alloc::sync::Arc;

pub use block_dev::BlockDevice;
pub const BLOCK_SZ: usize = 4096;
use lazy_static::*;

lazy_static! {
    pub static ref BLOCK_DEVICE: Arc<dyn BlockDevice> = Arc::new(BlockDeviceImpl::new());
}
