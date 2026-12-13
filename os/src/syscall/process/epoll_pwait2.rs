use super::*;

pub fn sys_epoll_pwait2(
    epfd: usize,
    events_ptr: usize,
    maxevents: i32,
    timeout_ptr: usize,
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> isize {
    let deadline_ns = if timeout_ptr == 0 {
        None
    } else {
        let mm = current_user_mm();
        let Some(timeout) = try_translated_read(&mm, timeout_ptr as *const EpollPwait2TimeSpec)
        else {
            return EFAULT.as_isize();
        };
        if timeout.tv_sec < 0 || timeout.tv_nsec < 0 || timeout.tv_nsec >= 1_000_000_000 {
            return EINVAL.as_isize();
        }
        Some(
            get_time_us()
                .saturating_mul(1_000)
                .saturating_add((timeout.tv_sec as usize).saturating_mul(1_000_000_000))
                .saturating_add(timeout.tv_nsec as usize),
        )
    };
    epoll_pwait_common(
        epfd,
        events_ptr,
        maxevents,
        deadline_ns,
        sigmask_ptr,
        sigsetsize,
    )
}
