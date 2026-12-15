use super::*;

#[allow(dead_code)]
pub fn sys_sigprocmask(
    how: i32,
    set_ptr: *const usize,
    oldset_ptr: *mut usize,
    _sigsetsize: usize,
) -> isize {
    let mm = current_user_mm();

    let set_flags = if set_ptr.is_null() {
        None
    } else {
        let Ok(set_val) = read_user(&mm, set_ptr) else {
            return EFAULT.as_isize();
        };
        let mut flags = SignalFlags::from_bits_truncate(set_val as u64);
        flags.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);
        Some(flags)
    };

    let task = current_task().unwrap();
    let old_mask = task.signal_mask().bits() as usize;
    if !oldset_ptr.is_null() && write_user(&mm, oldset_ptr, old_mask).is_err() {
        return EFAULT.as_isize();
    }

    if let Some(set_flags) = set_flags {
        const SIG_BLOCK: i32 = 0;
        const SIG_UNBLOCK: i32 = 1;
        const SIG_SETMASK: i32 = 2;
        let mut mask = SignalFlags::from_bits_truncate(old_mask as u64);
        match how {
            SIG_BLOCK => mask.insert(set_flags),
            SIG_UNBLOCK => mask.remove(set_flags),
            SIG_SETMASK => mask = set_flags,
            _ => return EINVAL.as_isize(),
        }
        task.replace_signal_mask(mask);
    }
    0
}
