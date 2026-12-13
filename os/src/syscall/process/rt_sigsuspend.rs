use super::*;

pub fn sys_rt_sigsuspend(mask_ptr: *const usize, sigsetsize: usize) -> isize {
    if sigsetsize != core::mem::size_of::<usize>() {
        return EINVAL.as_isize();
    }
    if mask_ptr.is_null() {
        return EFAULT.as_isize();
    }

    let mm = current_user_mm();
    let Some(mask_bits) = try_translated_read(&mm, mask_ptr) else {
        return EFAULT.as_isize();
    };
    let mut temporary_mask = SignalFlags::from_bits_truncate(mask_bits as u64);
    temporary_mask.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    let task = current_task().unwrap();
    let original_mask = {
        let mut inner = task.inner_exclusive_access();
        let original_mask = inner.blocked;
        inner.blocked = temporary_mask;
        original_mask
    };

    loop {
        let blocked = block_current_and_run_next_if_task(|inner| {
            let thread_pending = inner.pending.flags();
            let shared_pending = inner.signal.exclusive_access().pending_flags();
            let mut deliverable = thread_pending | shared_pending;
            deliverable.remove(inner.blocked);
            deliverable.is_empty()
        });

        if !blocked {
            task.inner_exclusive_access().sigsuspend_saved_mask = Some(original_mask);
            return EINTR.as_isize();
        }
    }
}
