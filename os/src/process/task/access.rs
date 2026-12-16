//! Copy resource handles while holding the task lock. Resource operations
//! (including credentials reads) run after releasing that lock.
use super::{Cred, FileDescriptorTable, FsStruct, TaskStatus, TaskStruct};
use crate::{
    ipc::namespace::NsProxy,
    mm::MemorySet,
    process::signal::{SigHand, Signal},
    sync::MPSafeCell,
};
use alloc::{string::String, sync::Arc};

pub(crate) struct TaskSnapshot {
    pub ppid: usize,
    pub state: TaskStatus,
    pub ids: (u32, u32, u32, u32),
    pub locked_bytes: usize,
    pub oom_score_adj: i32,
}

impl TaskStruct {
    pub(crate) fn snapshot(&self) -> TaskSnapshot {
        let inner = self.inner_exclusive_access();
        let ppid = inner.relations.parent.upgrade().map_or(0, |p| p.getpid());
        let state = inner.sched.state;
        let locked_bytes = inner.resources.locked_bytes;
        let oom_score_adj = inner.lifecycle.oom_score_adj;
        let cred = inner.resources.cred.clone();
        drop(inner);
        let cred = cred.exclusive_access();
        TaskSnapshot {
            ppid,
            state,
            locked_bytes,
            oom_score_adj,
            ids: (cred.uid(), cred.euid(), cred.gid(), cred.egid()),
        }
    }
    pub(crate) fn set_oom_score_adj(&self, value: i32) {
        self.inner_exclusive_access().lifecycle.oom_score_adj = value;
    }
    pub(crate) fn exe_path(&self) -> String {
        self.inner_exclusive_access().resources.exe_path.clone()
    }
    pub(crate) fn mm(&self) -> Option<Arc<MemorySet>> {
        self.inner_exclusive_access().resources.mm.clone()
    }
    pub(crate) fn fs(&self) -> Arc<MPSafeCell<FsStruct>> {
        self.inner_exclusive_access().resources.fs.clone()
    }
    pub(crate) fn files(&self) -> Arc<MPSafeCell<FileDescriptorTable>> {
        self.inner_exclusive_access().resources.files.clone()
    }
    pub(crate) fn cred(&self) -> Arc<MPSafeCell<Cred>> {
        self.inner_exclusive_access().resources.cred.clone()
    }
    pub(crate) fn nsproxy(&self) -> Arc<NsProxy> {
        self.inner_exclusive_access().resources.nsproxy.clone()
    }
    pub(crate) fn signal(&self) -> Arc<MPSafeCell<Signal>> {
        self.inner_exclusive_access().signals.signal.clone()
    }
    pub(crate) fn signal_hand(&self) -> Arc<MPSafeCell<SigHand>> {
        self.inner_exclusive_access().signals.signal_hand.clone()
    }
}

impl TaskStruct {
    pub(crate) fn pgid(&self) -> usize {
        self.inner_exclusive_access().relations.pgid
    }
    pub(crate) fn sid(&self) -> usize {
        self.inner_exclusive_access().relations.sid
    }
    pub(crate) fn parent_pid(&self) -> Option<usize> {
        self.inner_exclusive_access()
            .relations
            .parent
            .upgrade()
            .map(|p| p.getpid())
    }
    pub(crate) fn create_session(&self) -> Result<usize, crate::errno::Errno> {
        let pid = self.gettid();
        let mut inner = self.inner_exclusive_access();
        if inner.relations.pgid == pid {
            return Err(crate::errno::Errno::EPERM);
        }
        inner.relations.sid = pid;
        inner.relations.pgid = pid;
        Ok(pid)
    }
    pub(crate) fn join_group(&self, pgid: usize, sid: usize) -> Result<(), crate::errno::Errno> {
        use crate::errno::Errno::EPERM;
        if pgid != self.getpid()
            && !crate::process::list_pids()
                .into_iter()
                .filter_map(crate::process::get_process)
                .any(|p| {
                    let inner = p.inner_exclusive_access();
                    inner.relations.pgid == pgid && inner.relations.sid == sid
                })
        {
            return Err(EPERM);
        }
        let mut inner = self.inner_exclusive_access();
        if inner.relations.sid != sid || sid == self.getpid() {
            return Err(EPERM);
        }
        inner.relations.pgid = pgid;
        Ok(())
    }
    pub(crate) fn add_locked_bytes(&self, len: usize) {
        let mut inner = self.inner_exclusive_access();
        inner.resources.locked_bytes = inner.resources.locked_bytes.saturating_add(len);
    }
    pub(crate) fn set_robust_list(&self, head: usize) {
        self.inner_exclusive_access().lifecycle.robust_list = head;
    }

    pub(crate) fn robust_list(&self) -> usize {
        self.inner_exclusive_access().lifecycle.robust_list
    }

    pub(crate) fn set_clear_child_tid(&self, ptr: usize) {
        self.inner_exclusive_access().lifecycle.clear_child_tid = ptr;
    }
    pub(crate) fn start_time(&self) -> u64 {
        self.inner_exclusive_access().lifecycle.start_time
    }
    pub(crate) fn personality(&self, change: Option<usize>) -> usize {
        let mut inner = self.inner_exclusive_access();
        let old = inner.lifecycle.personality;
        if let Some(new) = change {
            inner.lifecycle.personality = new;
        }
        old
    }
    pub(crate) fn name(&self) -> [u8; 10] {
        self.inner_exclusive_access().lifecycle.comm
    }
    pub(crate) fn set_name(&self, name: &str) {
        self.inner_exclusive_access().lifecycle.set_name(name)
    }
    #[cfg(target_arch = "riscv64")]
    pub(crate) fn trap_address(&self) -> usize {
        self.inner_exclusive_access().thread.trap_ctx
    }
    #[cfg(target_arch = "loongarch64")]
    pub(crate) fn kernel_stack_top(&self) -> usize {
        self.inner_exclusive_access().kernel_stack.get_top()
    }
}
impl super::TaskLifecycle {
    pub(super) fn set_name(&mut self, name: &str) {
        self.comm.fill(0);
        let n = name.len().min(self.comm.len() - 1);
        self.comm[..n].copy_from_slice(&name.as_bytes()[..n]);
    }
}

impl TaskStruct {
    pub(crate) fn unshare_ipc(&self) {
        let proxy = Arc::new(NsProxy::new(crate::ipc::namespace::IPCNamespace::new()));
        let old = core::mem::replace(&mut self.inner_exclusive_access().resources.nsproxy, proxy);
        drop(old);
    }
}
