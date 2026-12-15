use super::*;

pub fn sys_rt_sigsuspend(mask_ptr: *const usize, sigsetsize: usize) -> isize {
    if sigsetsize != core::mem::size_of::<usize>() {
        return EINVAL.as_isize();
    }
    if mask_ptr.is_null() {
        return EFAULT.as_isize();
    }

    let mm = current_user_mm();
    let Ok(mask_bits) = read_user(&mm, mask_ptr) else {
        return EFAULT.as_isize();
    };
    let mut temporary_mask = SignalFlags::from_bits_truncate(mask_bits as u64);
    temporary_mask.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    crate::process::signal::suspend_with_mask(temporary_mask);
    EINTR.as_isize()
}
