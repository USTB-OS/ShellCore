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
        let Some(set_val) = try_translated_read(&mm, set_ptr) else {
            return EFAULT.as_isize();
        };
        let mut flags = SignalFlags::from_bits_truncate(set_val as u64);
        flags.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);
        Some(flags)
    };

    let task = current_task().unwrap();
    let old_mask = task.inner_exclusive_access().blocked.bits() as usize;
    if !oldset_ptr.is_null() && !try_translated_write(&mm, oldset_ptr, old_mask) {
        return EFAULT.as_isize();
    }

    if let Some(set_flags) = set_flags {
        const SIG_BLOCK: i32 = 0;
        const SIG_UNBLOCK: i32 = 1;
        const SIG_SETMASK: i32 = 2;
        let mut inner = task.inner_exclusive_access();
        match how {
            SIG_BLOCK => inner.blocked.insert(set_flags),
            SIG_UNBLOCK => inner.blocked.remove(set_flags),
            SIG_SETMASK => inner.blocked = set_flags,
            _ => return EINVAL.as_isize(),
        }
    }
    0
}
