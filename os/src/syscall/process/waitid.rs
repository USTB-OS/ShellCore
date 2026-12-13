use super::*;

pub fn sys_waitid(idtype: i32, id: i32, infop: *mut SigInfo, options: i32) -> isize {
    if infop.is_null() {
        return EFAULT.as_isize();
    }

    if options & (WEXITED | WSTOPPED | WCONTINUED) == 0 {
        return EINVAL.as_isize();
    }

    let supported = WEXITED | WNOHANG | WNOWAIT;
    if options & !supported != 0 {
        return EINVAL.as_isize();
    }

    if options & WEXITED == 0 {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();

    loop {
        let task = current_task().unwrap();
        let proc = task.clone();
        let mut proc_inner = proc.inner_exclusive_access();
        let mut child_pid: usize = 0;
        let mut exit_code = 0;
        let mut child_idx: Option<usize> = None;
        let mut has_match = false;

        for (idx, child) in proc_inner.children.iter().enumerate() {
            let child_pid_now = child.getpid();
            //是否找到匹配选项
            let matches = match idtype {
                P_ALL => true,
                P_PID => child_pid_now == id as usize,
                P_PGID => child.inner_exclusive_access().pgid == id as usize,
                _ => return EINVAL.as_isize(),
            };

            if !matches {
                continue;
            }

            has_match = true;
            let child_inner = child.inner_exclusive_access();
            if child_inner.state == crate::task::TaskStatus::Zombie {
                child_pid = child_pid_now;
                exit_code = child_inner.exit_code;
                child_idx = Some(idx);
                break;
            }
        }
        //若未匹配上
        if child_pid == 0 {
            if !has_match {
                return ECHILD.as_isize();
            }
            //非阻塞选项的处理
            if options & WNOHANG != 0 {
                /// 需要写入一个全零的 siginfo 结构体
                if infop.is_null() {
                    return 0;
                }
                let info = SigInfo {
                    si_signo: 0,
                    si_errno: 0,
                    si_code: 0,
                    _pad0: 0,
                    si_pid: 0,
                    si_uid: 0,
                    si_status: 0,
                    _pad1: 0,
                    _pad: [0; 12],
                };
                drop(proc_inner);
                if try_translated_write(&mm, infop, info) {
                    return 0;
                } else {
                    return EFAULT.as_isize();
                }
            }
            drop(proc_inner);
            waitid_block_current(&proc, idtype, id);
            continue;
        }

        let info = {
            let (si_code, si_status) = if exit_code >= 0 {
                //正常退出，sicode为1
                (1, exit_code)
            } else {
                let signal = -exit_code;
                let code = if signal == 8 || signal == 11 {
                    3 //core_dumped
                } else {
                    2 //killed
                };
                (code, signal)
            };

            SigInfo {
                si_signo: 17, //神必规范(?SIGCHLD_NUM),
                si_errno: 0,
                si_code,
                _pad0: 0,
                si_pid: child_pid as i32,
                si_uid: 0,
                si_status,
                _pad1: 0,
                _pad: [0; 12],
            }
        };
        // User-memory writes may resolve COW and obtain the current task
        // lock.  Do not hold proc_inner across that operation.
        drop(proc_inner);
        if !try_translated_write(&mm, infop, info) {
            return EFAULT.as_isize();
        }

        if options & WNOWAIT == 0 {
            let mut proc_inner = proc.inner_exclusive_access();
            if child_idx.is_some() {
                if let Some(idx) = proc_inner
                    .children
                    .iter()
                    .position(|child| child.getpid() == child_pid)
                {
                    proc_inner.children.remove(idx);
                } else {
                    return ECHILD.as_isize();
                }
            } else {
                panic!("sys_waitid: logic error, child_pid is set but child_idx is None?");
            }
            drop(proc_inner);
            crate::process::remove_process(child_pid);
        }

        return 0;
    }
}
