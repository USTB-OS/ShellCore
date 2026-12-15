use super::*;
pub fn sys_setpgid(pid: usize, pgid: usize) -> isize {
    let caller = current_task().unwrap();
    let pid = if pid == 0 { caller.gettid() } else { pid };
    let Some(target) = get_process(pid) else {
        return ESRCH.as_isize();
    };
    if pid != caller.gettid() && target.parent_pid() != Some(caller.gettid()) {
        return ESRCH.as_isize();
    }
    target
        .join_group(if pgid == 0 { pid } else { pgid }, caller.sid())
        .map_or_else(|e| e.as_isize(), |_| 0)
}
