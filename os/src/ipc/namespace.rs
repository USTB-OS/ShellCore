//! Namespace sharing is determined by the task's Arc<NsProxy>.
use super::{
    msg::{Channel, MsgGetFlags, MsgManager},
    shm::{Shm, ShmManager},
};
use crate::errno::Errno;
use alloc::sync::Arc;
use spin::Mutex;

pub struct NsProxy {
    ipc: Arc<IPCNamespace>,
}
impl NsProxy {
    pub fn new(ipc: IPCNamespace) -> Self {
        Self { ipc: Arc::new(ipc) }
    }
    pub fn ipc_namespace(&self) -> Arc<IPCNamespace> {
        self.ipc.clone()
    }
}
pub struct IPCNamespace {
    messages: Mutex<MsgManager>,
    segments: Mutex<ShmManager>,
}
impl IPCNamespace {
    pub fn new() -> Self {
        Self {
            messages: Mutex::new(MsgManager::new()),
            segments: Mutex::new(ShmManager::new()),
        }
    }
    pub(crate) fn message_queue(&self, id: u32) -> Result<Arc<Channel>, Errno> {
        self.messages.lock().get_queue(id)
    }

    pub(crate) fn msgget(&self, key: u32, flags: usize, uid: u32, gid: u32) -> Result<u32, Errno> {
        self.messages.lock().msgget(
            key,
            MsgGetFlags::from_bits_truncate(flags),
            (flags & 0o777) as u16,
            uid,
            gid,
        )
    }

    pub(crate) fn remove_queue(&self, id: u32, uid: u32) -> Result<(), Errno> {
        let queue = self.messages.lock().unlink(id, uid)?;
        queue.changed();
        Ok(())
    }
    pub(crate) fn segment(&self, id: u32) -> Result<Arc<Shm>, Errno> {
        self.segments.lock().get_shm(id).ok_or(Errno::EINVAL)
    }

    pub(crate) fn shmget(
        &self,
        key: i32,
        size: usize,
        flags: i32,
        pid: usize,
        uid: u32,
        gid: u32,
    ) -> Result<u32, Errno> {
        self.segments
            .lock()
            .get_or_create(key, size, flags, pid, uid, gid)
    }

    pub(crate) fn remove_segment(&self, id: u32, uid: u32) -> Result<(), Errno> {
        self.segments.lock().remove_shm(id, uid)
    }
}
pub fn current_ipc_namespace() -> Arc<IPCNamespace> {
    crate::process::current_task()
        .unwrap()
        .nsproxy()
        .ipc_namespace()
}
