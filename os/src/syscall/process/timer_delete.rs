use super::*;

/// 删除POSIX定时器（系统调用111）。
pub fn sys_timer_delete(timer_id: i32) -> isize {
    let owner_pid = current_task().unwrap().getpid();
    if delete_posix_timer(timer_id, owner_pid) {
        0
    } else {
        EINVAL.as_isize()
    }
}
