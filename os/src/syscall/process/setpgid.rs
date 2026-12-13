use super::*;

pub fn sys_setpgid(pid: usize, pgid: usize) -> isize {
    let task = current_task().unwrap();
    let current_proc = task.clone();
    let target_pid = if pid == 0 { current_proc.pid.0 } else { pid };

    let Some(proc) = get_process(target_pid) else {
        return ESRCH.as_isize();
    };

    let current_sid = current_proc.inner_exclusive_access().sid;
    if target_pid != current_proc.pid.0 {
        let parent_is_current = proc
            .inner_exclusive_access()
            .parent
            .upgrade()
            .map_or(false, |parent| parent.getpid() == current_proc.pid.0);
        if !parent_is_current {
            return ESRCH.as_isize();
        }
    }

    let target_pgid = if pgid == 0 { target_pid } else { pgid };
    {
        let inner = proc.inner_exclusive_access();
        if inner.sid != current_sid {
            return EPERM.as_isize();
        }
        if inner.sid == target_pid {
            return EPERM.as_isize();
        }
    }

    if target_pgid != target_pid && !process_group_exists_in_session(target_pgid, current_sid) {
        return EPERM.as_isize();
    }

    proc.inner_exclusive_access().pgid = target_pgid;
    0
}
