use super::{Dentry, OpenFlags, PollEvents, PollQueue, Stat};
use crate::mm::UserBuffer;
use crate::syscall::errno::Errno;
use alloc::{sync::Arc, vec::Vec};
use core::any::Any;

/// trait File for all file types
pub trait File: Send + Sync + Any {
    /// 打开方式是否允许读，与当前有无数据无关。
    fn readable(&self) -> bool;
    /// 打开方式是否允许写，与当前有无缓冲空间无关。
    fn writable(&self) -> bool;
    /// 顺序读写。已传输部分数据时返回实际字节数，未取得进展时才返回错误。
    /// 非阻塞操作暂时无法完成时返回 EAGAIN，读到文件末尾返回 Ok(0)。
    fn read(&self, _buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        Err(Errno::EINVAL)
    }
    fn write(&self, _buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        Err(Errno::EINVAL)
    }

    /// 定位读写不改变共享文件偏移。流式文件默认不支持定位。
    fn read_at(&self, _offset: usize, _buf: UserBuffer) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    fn write_at(&self, _offset: usize, _buf: UserBuffer) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    /// 单次读取元数据快照，权限从 Stat::permissions 派生。
    fn get_stat(&self) -> Stat;
    /// 获取目录下的所有目录项
    fn getdents(&self, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::ENOTDIR)
    }
    /// 获取文件的 Dentry
    fn get_dentry(&self) -> Option<Arc<Dentry>> {
        None
    }
    fn lseek(&self, _offset: isize, _whence: i32) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    /// 一次查询读写就绪状态，挂断和错误无须订阅。
    fn poll(&self, interests: PollEvents) -> PollEvents {
        interests.ready(self.readable(), self.writable())
    }

    /// 注册等待后必须再次查询，避免遗漏注册窗口内的通知。
    fn poll_wait_queues(&self, _interests: PollEvents) -> Vec<PollQueue> {
        Vec::new()
    }
    /// ioctl 设备控制，默认返回 ENOTTY（不支持的 ioctl 请求）
    fn ioctl(
        &self,
        _request: u32,
        _argp: usize,
        _mm: &crate::mm::MemorySet,
    ) -> Result<usize, Errno> {
        Err(Errno::ENOTTY)
    }
}

impl dyn File {
    pub(crate) fn as_any(&self) -> &dyn Any {
        self
    }
}
