use super::*;

pub fn sys_epoll_pwait(
    epfd: usize,
    events_ptr: usize,
    maxevents: i32,
    timeout_ms: i32,
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> isize {
    let deadline_ns = if timeout_ms < 0 {
        None
    } else {
        Some(
            get_time_us()
                .saturating_mul(1_000)
                .saturating_add((timeout_ms as usize).saturating_mul(1_000_000)),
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
