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
    task.queue_signal(flag);
    0
}
