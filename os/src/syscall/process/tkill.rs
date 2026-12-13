use super::*;

pub fn sys_tkill(tid: usize, signum: i32) -> isize {
    //warn!("sys_tkill called with tid={}, signum={}", tid, signum);
    if signum < 0 || signum as usize > MAX_SIG {
        return EINVAL.as_isize();
    }

    let Some(task) = tid2task(tid) else {
        return ESRCH.as_isize();
    };

    if signum == 0 {
        return 0;
    }

    let Some(flag) = SignalFlags::from_bits(1 << (signum - 1)) else {
        return EINVAL.as_isize();
    };
    let is_unmaskable = flag.contains(SignalFlags::SIGKILL) || flag.contains(SignalFlags::SIGSTOP);

    let mut task_inner = task.inner_exclusive_access();
    task_inner.pending.insert(flag);
    let is_unblocked = !task_inner.blocked.contains(flag);
    if (is_unblocked || is_unmaskable)
        && matches!(task_inner.state, crate::task::TaskStatus::Blocked)
    {
        task_inner.signal_interrupted = true;
    }
    drop(task_inner);

    if is_unblocked || is_unmaskable {
        crate::process::wake_up_task(task);
    }

    0
}
