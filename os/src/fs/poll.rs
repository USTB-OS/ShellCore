//! 文件就绪事件。边沿触发和单次通知由 epoll 自行管理。
use crate::sync::{MPSafeCell, WaitQueue};
use alloc::sync::Arc;

pub type PollQueue = Arc<MPSafeCell<WaitQueue>>;

bitflags::bitflags! {
    pub struct PollEvents: u32 {
        const IN = 0x001;
        const OUT = 0x004;
        const ERR = 0x008;
        const HUP = 0x010;
    }
}

impl PollEvents {
    /// 只返回调用方请求的读写事件。ERR 和 HUP 由文件独立上报。
    pub(crate) fn ready(self, read: bool, write: bool) -> Self {
        let mut events = Self::empty();
        events.set(Self::IN, read);
        events.set(Self::OUT, write);
        self & events
    }
}
