use super::*;
pub fn sys_getppid() -> isize {
    current_task().unwrap().parent_pid().unwrap_or(0) as isize
}
