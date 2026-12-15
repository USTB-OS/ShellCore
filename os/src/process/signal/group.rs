use crate::process::{registry, wake_up_task, SignalFlags, TaskStatus, TaskStruct};
use alloc::{sync::Arc, vec::Vec};

pub(in crate::process) fn terminate_siblings(task: &TaskStruct) -> Vec<Arc<TaskStruct>> {
    let mut siblings = registry::threads(task.getpid());
    siblings.retain(|t| t.gettid() != task.gettid());
    for sibling in &siblings {
        let mut inner = sibling.inner_exclusive_access();
        inner.signals.pending.insert(SignalFlags::SIGKILL);
        inner.signals.term_signal = Some(9);
        if inner.sched.state == TaskStatus::Blocked {
            inner.signals.signal_interrupted = true;
        }
        inner.sched.need_resched = true;
        drop(inner);
        wake_up_task(sibling.clone());
    }
    siblings
}

pub(in crate::process) fn notify_parent(parent: &TaskStruct) {
    parent
        .signal()
        .exclusive_access()
        .insert_pending(SignalFlags::SIGCHLD);
    for thread in registry::threads(parent.getpid()) {
        let mut inner = thread.inner_exclusive_access();
        let deliverable = !inner.signals.blocked.contains(SignalFlags::SIGCHLD);
        if deliverable && matches!(inner.sched.state, TaskStatus::Blocked) {
            inner.signals.signal_interrupted = true;
        }
        drop(inner);
        if deliverable {
            crate::process::wake_up_task(thread);
        }
    }
}
fn default_signal_terminates(signal: SignalFlags) -> bool {
    !matches!(
        signal,
        SignalFlags::SIGCHLD
            | SignalFlags::SIGURG
            | SignalFlags::SIGWINCH
            | SignalFlags::SIGSTOP
            | SignalFlags::SIGCONT
    )
}

fn should_force_default_signal_exit(proc: &Arc<TaskStruct>, signal: SignalFlags) -> bool {
    if signal.contains(SignalFlags::SIGKILL) {
        return true;
    }
    let Some(signum) = signal.number() else {
        return false;
    };
    let proc_inner = proc.inner_exclusive_access();
    proc_inner
        .signals
        .signal_hand
        .exclusive_access()
        .action(signum - 1)
        .handler
        == 0
        && default_signal_terminates(signal)
}

pub(crate) fn send_process_signal(task: &Arc<TaskStruct>, flag: SignalFlags) {
    let terminate = should_force_default_signal_exit(task, flag);
    task.signal().exclusive_access().insert_pending(flag);
    for t in registry::threads(task.getpid()) {
        if terminate {
            t.inner_exclusive_access().signals.term_signal = flag.number().map(|n| n as i32);
        }
        wake_up_task(t);
    }
}

/// 终端中断对每个进程只投递一次，唤醒组内线程重新检查信号。
pub(crate) fn interrupt_group(target_pgid: usize) {
    use alloc::collections::BTreeMap;
    let tasks: alloc::vec::Vec<Arc<TaskStruct>> = crate::process::registry::tasks();
    let mut targets = BTreeMap::<usize, Arc<TaskStruct>>::new();
    for task in &tasks {
        if task.pgid() == target_pgid {
            targets.entry(task.getpid()).or_insert_with(|| task.clone());
        }
    }

    for (tgid, proc) in targets {
        let sig = proc.signal();
        sig.exclusive_access().insert_pending(SignalFlags::SIGINT);
        for task in tasks.iter().filter(|task| task.getpid() == tgid) {
            wake_up_task(task.clone());
        }
    }
}
