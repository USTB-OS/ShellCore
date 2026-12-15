use super::*;

pub fn sys_rt_sigpending(sigset_ptr: *mut SigSet, sigsetsize: usize) -> isize {
    if sigsetsize != 8 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let pending = task.pending_and_mask().0.bits() as usize;
    if write_user(&mm, sigset_ptr, pending).is_err() {
        return EFAULT.as_isize();
    }
    0
}
