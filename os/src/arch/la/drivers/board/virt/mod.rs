//! virtio_blk device driver

mod virtio_blk;
mod virtio_net;

pub use virtio_blk::*;

#[allow(unused)]
use crate::arch::drivers::pci;
use crate::drivers::block::BlockDevice;
use crate::drivers::DeviceType;
use alloc::sync::Arc;
use lazy_static::*;
pub type BlockDeviceImpl = virtio_blk::VirtIOBlock;
pub type NetDeviceImpl = virtio_net::VirtIONetWrapper;

impl BlockDevice for VirtIOBlock {
    fn raw_read_block(&self, block_id: usize, buf: &mut [u8]) -> Result<(), crate::errno::Errno> {
        let len = buf.len();
        // 扇区大小
        const SECTOR_SIZE: usize = 512;
        // 4096 / 512 = 8
        let sectors = len / SECTOR_SIZE;

        let mut driver = self.inner.exclusive_access();

        let start_sector = block_id * sectors;
        // 滑动窗口说是
        for i in 0..sectors {
            let offset = i * SECTOR_SIZE;
            let sub_buf = &mut buf[offset..offset + SECTOR_SIZE];
            driver
                .read_blocks(start_sector + i, sub_buf)
                .map_err(|_| crate::errno::Errno::EIO)?;
        }
        Ok(())
    }
    fn raw_write_block(&self, block_id: usize, buf: &[u8]) -> Result<(), crate::errno::Errno> {
        // 与 read_block 类似
        let len = buf.len();
        const SECTOR_SIZE: usize = 512;
        let sectors = len / SECTOR_SIZE;

        let mut driver = self.inner.exclusive_access();
        let start_sector = block_id * sectors;

        for i in 0..sectors {
            let offset = i * SECTOR_SIZE;
            let sub_buf = &buf[offset..offset + SECTOR_SIZE];
            driver
                .write_blocks(start_sector + i, sub_buf)
                .map_err(|_| crate::errno::Errno::EIO)?;
        }
        Ok(())
    }
}
