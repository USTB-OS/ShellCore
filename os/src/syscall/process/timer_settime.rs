use super::*;

/// 设置、启动、解除或重新设置POSIX定时器（系统调用110）。
pub fn sys_timer_settime(
    timer_id: i32,
    flags: i32,
    new_value: *const ITimerSpec,
    old_value: *mut ITimerSpec,
) -> isize {
    const TIMER_ABSTIME: i32 = 1;

    if flags & !TIMER_ABSTIME != 0 {
        return EINVAL.as_isize();
    }
    if new_value.is_null() {
        return EFAULT.as_isize();
    }

    let mm = current_user_mm();
    let owner_pid = current_task().unwrap().getpid();
    let Ok(new_spec) = read_user(&mm, new_value) else {
        return EFAULT.as_isize();
    };
    let Some(previous) = get_posix_timer_spec(timer_id, owner_pid) else {
        return EINVAL.as_isize();
    };

    if set_posix_timer(timer_id, owner_pid, new_spec, flags & TIMER_ABSTIME != 0).is_none() {
        return EINVAL.as_isize();
    }
    if !old_value.is_null() && write_user(&mm, old_value, previous).is_err() {
        return EFAULT.as_isize();
    }
    0
}
