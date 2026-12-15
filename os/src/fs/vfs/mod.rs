//! 文件系统实现的 inode 接口。文件偏移、用户缓冲区及打开标志由 File 管理。
mod directory;
mod metadata;
mod pages;

pub use directory::InodeDirectory;
pub use metadata::InodeMetadata;
pub use pages::InodePages;

use crate::syscall::errno::Errno;
use core::any::Any;

/// 各文件系统自行管理数据布局。短读写返回已完成的字节数。
pub trait VfsInode: Send + Sync + Any + InodeMetadata + InodeDirectory + InodePages {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno>;
    fn write_at(&self, _offset: usize, _buf: &[u8]) -> Result<usize, Errno> {
        Err(Errno::EROFS)
    }
    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        Err(Errno::EROFS)
    }
}
