//! Namespace sharing is determined by the task's Arc<NsProxy>.
use super::{msg::MsgManager, shm::ShmManager};
use alloc::sync::Arc;
use spin::{Mutex, MutexGuard};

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
    pub(crate) fn messages(&self) -> MutexGuard<'_, MsgManager> {
        self.messages.lock()
    }
    pub(crate) fn segments(&self) -> MutexGuard<'_, ShmManager> {
        self.segments.lock()
    }
}
pub fn current_ipc_namespace() -> Arc<IPCNamespace> {
    crate::process::current_task()
        .unwrap()
        .nsproxy()
        .ipc_namespace()
}
