//! Child selection, blocking and reaping share a single predicate.
use super::{
    scheduler::wait::{block_current_and_run_next_if_mp, wake_up_all_mp},
    TaskStruct,
};
use crate::errno::Errno;
use alloc::sync::Arc;

#[derive(Clone, Copy)]
pub(crate) enum WaitTarget {
    Any,
    Pid(usize),
    Group(usize),
}

/// A zombie leader becomes waitable only after the last thread exits.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum WaitState {
    Live,
    Available,
    Claimed,
}

pub(crate) struct ChildExit {
    pub pid: usize,
    pub code: i32,
}

enum Scan {
    Missing,
    Pending,
    Ready(Arc<TaskStruct>, ChildExit),
}

fn scan(parent: &TaskStruct, target: WaitTarget, claim: bool) -> Scan {
    let inner = parent.inner_exclusive_access();
    let mut result = Scan::Missing;
    for child in &inner.relations.children {
        let mut c = child.inner_exclusive_access();
        match target {
            WaitTarget::Pid(pid) if pid != child.getpid() => continue,
            WaitTarget::Group(group) if group != c.relations.pgid => continue,
            _ => {}
        }
        if c.lifecycle.wait_state == WaitState::Available {
            if claim {
                c.lifecycle.wait_state = WaitState::Claimed;
            }
            return Scan::Ready(
                child.clone(),
                ChildExit {
                    pid: child.getpid(),
                    code: c.lifecycle.exit_code,
                },
            );
        }
        result = Scan::Pending;
    }
    result
}

impl TaskStruct {
    /// Copy out without a task lock. A fault releases the claim, so the
    /// caller can retry and other waiters cannot reap the same child twice.
    pub(crate) fn wait_child(
        &self,
        target: WaitTarget,
        nohang: bool,
        nowait: bool,
        report: impl FnOnce(Option<&ChildExit>) -> Result<(), Errno>,
    ) -> Result<usize, Errno> {
        let queue = self.signal().exclusive_access().wait_chldexit.clone();
        loop {
            match scan(self, target, !nowait) {
                Scan::Missing => return Err(Errno::ECHILD),
                Scan::Pending if nohang => {
                    report(None)?;
                    return Ok(0);
                }
                Scan::Pending => {
                    block_current_and_run_next_if_mp(&queue, || {
                        matches!(scan(self, target, false), Scan::Pending)
                    });
                }
                Scan::Ready(child, event) => {
                    let result = report(Some(&event));
                    if !nowait {
                        if result.is_err() {
                            child.inner_exclusive_access().lifecycle.wait_state =
                                WaitState::Available;
                        } else {
                            self.inner_exclusive_access()
                                .relations
                                .children
                                .retain(|c| !Arc::ptr_eq(c, &child));
                        }
                        wake_up_all_mp(&queue);
                    }
                    return result.map(|_| event.pid);
                }
            }
        }
    }
}

pub(super) fn wake_child_exit_waiters(parent: &TaskStruct) {
    let queue = parent.signal().exclusive_access().wait_chldexit.clone();
    wake_up_all_mp(&queue);
}
