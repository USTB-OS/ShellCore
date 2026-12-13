use super::*;

/// libc's epoll_wait() is implemented with epoll_pwait(..., NULL, 0) on
/// RISC-V, but keep this helper for in-kernel callers.
pub fn sys_epoll_wait(epfd: usize, events_ptr: usize, maxevents: i32, timeout_ms: i32) -> isize {
    sys_epoll_pwait(epfd, events_ptr, maxevents, timeout_ms, 0, 0)
}
