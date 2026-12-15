use super::*;
use crate::process::signal::send_process_signal;

pub fn sys_kill(pid: isize, signum: i32) -> isize {
    if signum < 0 || signum as usize > MAX_SIG {
        return EINVAL.as_isize();
    }
    let signal = if signum == 0 {
        None
    } else {
        let Some(flag) = SignalFlags::from_bits(1u64 << (signum - 1)) else {
            return EINVAL.as_isize();
        };
        Some(flag)
    };
    if pid > 0 {
        let Some(task) = get_process(pid as usize) else {
            return ESRCH.as_isize();
        };
        if let Some(flag) = signal {
            send_process_signal(&task, flag)
        }
        return 0;
    }
    let group = if pid == 0 {
        current_task().unwrap().pgid()
    } else {
        pid.unsigned_abs()
    };
    let mut found = false;
    for task in list_pids().into_iter().filter_map(get_process) {
        if task.pgid() != group || (signal.is_some() && task.getpid() == 1) {
            continue;
        }
        found = true;
        if let Some(flag) = signal {
            send_process_signal(&task, flag)
        }
    }
    if found {
        0
    } else {
        ESRCH.as_isize()
    }
}
