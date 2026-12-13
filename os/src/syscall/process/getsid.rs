use super::*;

pub fn sys_getsid(pid: usize) -> isize {
    let task = current_task().unwrap();

    // 如果 pid 为 0，获取当前进程的 sid
    if pid == 0 {
        let inner = task.inner_exclusive_access();
        return inner.sid as isize;
    }

    if let Some(proc) = get_process(pid) {
        let inner = proc.inner_exclusive_access();
        inner.sid as isize
    } else {
        return ESRCH.as_isize();
    }
}
