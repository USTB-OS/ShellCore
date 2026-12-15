//! virtio_blk device driver

mod net;
mod sata_blk;

pub use sata_blk::*;

#[allow(unused)]
use crate::arch::drivers::pci;
use crate::drivers::block::BlockDevice;
use crate::drivers::DeviceType;
use alloc::sync::Arc;
use lazy_static::*;
pub type BlockDeviceImpl = SataBlock;
pub type NetDeviceImpl = net::LA2k1000NetWrapper;

impl BlockDevice for SataBlock {
    fn raw_read_block(&self, block_id: usize, buf: &mut [u8]) -> Result<(), crate::errno::Errno> {
        if !self.read_block(block_id as u64, buf) {
            return Err(crate::errno::Errno::EIO);
        }
        Ok(())
    }
    fn raw_write_block(&self, block_id: usize, buf: &[u8]) -> Result<(), crate::errno::Errno> {
        if !self.write_block(block_id as u64, buf) {
            return Err(crate::errno::Errno::EIO);
        }
        Ok(())
    }
}
