//! Task-local signal operations. Never acquire a runqueue while holding the task lock.
use super::{SignalAltStack, SignalFlags};
use crate::process::{wake_up_task, TaskStatus, TaskStruct};
use alloc::sync::Arc;

impl TaskStruct {
    pub(crate) fn termination_signal(&self) -> Option<i32> {
        self.inner_exclusive_access().signals.term_signal
    }
    pub(crate) fn queue_signal(self: &Arc<Self>, flag: SignalFlags) {
        let mut inner = self.inner_exclusive_access();
        inner.signals.pending.insert(flag);
        let deliverable = !inner.signals.blocked.contains(flag)
            || flag.intersects(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);
        if deliverable
            && matches!(
                inner.sched.state,
                TaskStatus::Blocked | TaskStatus::BlockSaving
            )
        {
            inner.signals.signal_interrupted = true;
            drop(inner);
            wake_up_task(self.clone());
        }
    }
    pub(crate) fn signal_mask(&self) -> SignalFlags {
        self.inner_exclusive_access().signals.blocked
    }
    pub(crate) fn replace_signal_mask(&self, mut mask: SignalFlags) -> SignalFlags {
        mask.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);
        core::mem::replace(&mut self.inner_exclusive_access().signals.blocked, mask)
    }
    pub(crate) fn pending_and_mask(&self) -> (SignalFlags, SignalFlags) {
        let inner = self.inner_exclusive_access();
        let shared = inner.signals.signal.exclusive_access().pending_flags();
        (
            shared | inner.signals.pending.flags(),
            inner.signals.blocked,
        )
    }
    /// Select and dequeue under the same locks, including the shared queue.
    pub(crate) fn take_matching_signal(
        &self,
        target: SignalFlags,
    ) -> Result<Option<i32>, crate::errno::Errno> {
        let mut inner = self.inner_exclusive_access();
        let group = inner.signals.signal.clone();
        let mut shared = group.exclusive_access();
        let pending = shared.pending_flags() | inner.signals.pending.flags();
        if let Some(n) = (pending & target).number() {
            let flag = SignalFlags::from_bits_truncate(1u64 << (n - 1));
            if inner.signals.pending.contains(flag) {
                inner.signals.pending.remove(flag)
            } else {
                shared.remove_pending(flag)
            }
            return Ok(Some(n as i32));
        }
        if pending.intersects(!inner.signals.blocked | SignalFlags::SIGKILL | SignalFlags::SIGSTOP)
        {
            return Err(crate::errno::Errno::EINTR);
        }
        Ok(None)
    }
    pub(crate) fn alt_stack_and_sp(&self) -> (SignalAltStack, usize) {
        let inner = self.inner_exclusive_access();
        (inner.signals.signal_alt_stack, inner.get_trap_cx().get_sp())
    }
    pub(crate) fn set_alt_stack(&self, stack: SignalAltStack) {
        self.inner_exclusive_access().signals.signal_alt_stack = stack;
    }
}

pub(crate) fn suspend_with_mask(temporary_mask: SignalFlags) {
    let task = crate::process::current_task().unwrap();
    let original_mask = task.replace_signal_mask(temporary_mask);
    loop {
        let blocked = crate::process::scheduler::block_current_and_run_next_if_task(|inner| {
            let thread_pending = inner.signals.pending.flags();
            let shared_pending = inner.signals.signal.exclusive_access().pending_flags();
            let mut deliverable = thread_pending | shared_pending;
            deliverable.remove(inner.signals.blocked);
            deliverable.is_empty()
        });

        if !blocked {
            task.inner_exclusive_access().signals.sigsuspend_saved_mask = Some(original_mask);
            return;
        }
    }
}
