use super::*;

pub fn sys_rt_sigpending(sigset_ptr: *mut SigSet, sigsetsize: usize) -> isize {
    if sigsetsize != 8 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let (thread_pending, signal) = {
        let inner = task.inner_exclusive_access();
        (inner.pending.flags(), inner.signal.clone())
    };
    let mm = current_user_mm();

    let pending = (thread_pending | signal.exclusive_access().pending_flags()).bits() as usize;
    if write_user(&mm, sigset_ptr, pending).is_err() {
        return EFAULT.as_isize();
    }
    0
}
