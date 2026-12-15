use super::*;
pub fn sys_getpgid(pid: usize) -> isize {
    let target = if pid == 0 {
        current_task()
    } else {
        get_process(pid)
    };
    target.map_or(ESRCH.as_isize(), |task| task.pgid() as isize)
}
