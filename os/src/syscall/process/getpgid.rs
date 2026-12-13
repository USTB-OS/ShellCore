use super::*;

// 假装获取成功，返回 PGID 为 0
pub fn sys_getpgid(pid: usize) -> isize {
    let task = current_task().unwrap();

    // 如果 pid 为 0，表示获取当前进程的 pgid
    if pid == 0 {
        let inner = task.inner_exclusive_access();

        return inner.pgid as isize;
    }

    // 否则查找指定 pid 的进程
    if let Some(proc) = get_process(pid) {
        let inner = proc.inner_exclusive_access();
        inner.pgid as isize
    } else {
        -3 // ESRCH (No such process)
    }
}
