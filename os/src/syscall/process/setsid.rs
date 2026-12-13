use super::*;

/// 创建新会话，当前进程成为会话首进程（Session Leader）和进程组首进程
pub fn sys_setsid() -> isize {
    let task = current_task().unwrap();
    let proc = task.clone();
    let mut inner = proc.inner_exclusive_access();

    let pid = proc.pid.0;

    // POSIX 规定：如果当前进程已经是进程组组长，则 setsid 失败（返回 EPERM）
    if inner.pgid == pid {
        return EPERM.as_isize(); // EPERM (Operation not permitted)
    }

    // 将 sid 和 pgid 都设置为当前进程的 pid
    inner.sid = pid;
    inner.pgid = pid;

    pid as isize // 成功时返回新的会话 ID
}
