use crate::process::registry;
use crate::process::scheduler::{current_task, schedule};
use crate::process::signal::Sigpending;

use crate::process::task::{FileDescriptorTable, TaskContext, TaskStatus, TaskStruct};
use crate::process::INITTASK;
use crate::sync::MPSafeCell;
use alloc::sync::Arc;

/// pid of usertests app in make run TEST=1
pub const IDLE_PID: usize = 1;

pub(crate) fn exit_group(code: i32) -> ! {
    let task = current_task().unwrap();
    task.signal()
        .exclusive_access()
        .group_exit_code
        .get_or_insert(code);
    crate::process::signal::terminate_siblings(&task);
    drop(task);
    exit_current_and_run_next(code);
    unreachable!()
}

pub fn exit_current_and_run_next(exit_code: i32) {
    let task = match current_task() {
        Some(t) => t,
        None => {
            println!("No current task found in exit_current_and_run_next!");
            schedule(&mut TaskContext::zero_init() as *mut _);
            return;
        }
    };
    let pid = task.getpid();
    let (mm, robust_list, clear_child_tid) = {
        let inner = task.inner_exclusive_access();
        let mm = inner.resources.mm.as_ref().cloned();
        (mm, inner.lifecycle.robust_list, inner.lifecycle.clear_child_tid)
    };
    if let Some(mm) = mm {
        crate::process::futex::robust::cleanup(&mm, robust_list, task.gettid());
        crate::process::futex::clear_child_tid_and_wake(&mm, clear_child_tid);
    }

    task.recycle_on_exit(exit_code);

    if pid == IDLE_PID {
        println!(
            "[kernel] Idle process exit with exit_code {} ...",
            exit_code
        );
        panic!("All applications completed!");
    }

    // The leader may already have exited. Its parent keeps it alive until wait.
    let leader = task.group_leader.upgrade().unwrap_or_else(|| task.clone());
    let children = core::mem::take(&mut task.inner_exclusive_access().relations.children);
    if !children.is_empty() {
        for child in &children {
            let mut inner = child.inner_exclusive_access();
            inner.relations.parent = Arc::downgrade(&INITTASK);
            inner.relations.real_parent = Arc::downgrade(&INITTASK);
        }
        INITTASK
            .inner_exclusive_access()
            .relations
            .children
            .extend(children);
        crate::process::child_wait::wake_child_exit_waiters(&INITTASK);
    }
    if registry::unregister(&task) {
        crate::timer::TIMER_MANAGER.lock().cancel_alarm(pid);
        crate::process::remove_process_posix_timers(pid);
        let group_code = task.signal().exclusive_access().group_exit_code;
        let parent = {
            let mut inner = leader.inner_exclusive_access();
            if let Some(code) = group_code {
                inner.lifecycle.exit_code = code;
            }
            inner.lifecycle.wait_state = crate::process::child_wait::WaitState::Available;
            inner.relations.parent.upgrade()
        };
        if let Some(parent) = parent {
            crate::process::signal::notify_parent(&parent);
            crate::process::child_wait::wake_child_exit_waiters(&parent);
        }
    }
    drop(leader);
    drop(task);
    schedule(&mut TaskContext::zero_init() as *mut _);
}

impl TaskStruct {
    /// 线程退出时的清理工作
    fn recycle_on_exit(&self, exit_code: i32) {
        let mut inner = self.inner_exclusive_access();
        // 线程退出时，设置退出码、状态，并清理资源
        inner.lifecycle.exit_code = exit_code;

        inner.sched.state = TaskStatus::Zombie;
        inner.signals.pending = Sigpending::new();
        #[cfg(target_arch = "riscv64")]
        crate::mm::replace_current_mm(inner.resources.mm.as_deref(), None);
        let mm = inner.resources.mm.take();
        let vfork_completion = inner.lifecycle.vfork_completion.take();
        let files = core::mem::replace(
            &mut inner.resources.files,
            Arc::new(MPSafeCell::new(FileDescriptorTable::empty())),
        );
        drop(inner);
        drop(mm);
        drop(files);
        if let Some(completion) = vfork_completion {
            completion.complete();
        }
    }
}
