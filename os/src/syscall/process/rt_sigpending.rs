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
    if !try_translated_write(&mm, sigset_ptr, pending) {
        return EFAULT.as_isize();
    }
    0
}
