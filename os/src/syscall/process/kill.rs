use super::*;

pub fn sys_kill(pid: isize, signum: i32) -> isize {
    warn!("sys_kill called with pid={}, signum={}", pid, signum);
    if signum < 0 || signum as usize > MAX_SIG {
        return EINVAL.as_isize();
    }

    let current_task = current_task().unwrap();
    let current_pgid = current_task.inner_exclusive_access().pgid;

    let flag = if signum == 0 {
        // 忽略0号信号
        None
    } else {
        match SignalFlags::from_bits(1 << (signum - 1)) {
            Some(f) => Some(f),
            None => return EINVAL.as_isize(),
        }
    };

    if pid > 0 {
        // 发送给单pid
        // warn!("sys_kill: sending signal {} to PID {}", signum, pid);
        if let Some(proc) = get_process(pid as usize) {
            if signum == 0 {
                return 0;
            } // 探测成功

            let flag = flag.unwrap();
            let force_group_exit = should_force_default_signal_exit(&proc, flag);

            // 进程定向信号写入 PCB pending，并唤醒该进程的全部线程；SIGKILL 额外强制整个线程组退出。
            let signal = proc.inner_exclusive_access().signal.clone();
            signal.exclusive_access().insert_pending(flag);
            let target_tasks: Vec<Arc<TaskControlBlock>> = crate::process::registry::TID2TCB
                .exclusive_access()
                .values()
                .filter(|task| task.gettgid() == proc.gettgid())
                .cloned()
                .collect();

            for task_arc in target_tasks {
                //println!("sys_kill: waking up task T{} in PID {}", task_arc.gettid(), pid);
                let mut task_inner = task_arc.inner_exclusive_access();
                if force_group_exit {
                    task_inner.term_signal = Some(flag.bits().trailing_zeros() as i32 + 1);
                }
                drop(task_inner);
                crate::process::wake_up_task(task_arc);
            }
            return 0;
        } else {
            return ESRCH.as_isize();
        }
    } else if pid <= 0 {
        // 发送给进程组， 目前的逻辑还有问题，暂时这样
        let target_pgid = if pid == 0 {
            current_pgid
        } else {
            (-pid) as usize
        };

        if signum == 0 {
            // 仅探测：只需 PCB 锁，不存在锁顺序问题
            let mut success = false;
            for i in 1..4096 {
                if let Some(proc) = get_process(i) {
                    let inner = proc.inner_exclusive_access();
                    if inner.pgid == target_pgid {
                        success = true;
                        break;
                    }
                }
            }
            return if success { 0 } else { ESRCH.as_isize() };
        }

        let flag = flag.unwrap();

        // kill(0, sig) / kill(-pgid, sig) 面向进程组：信号写入每个目标进程的 PCB pending，并唤醒全部线程。
        let mut matched_tasks: Vec<(Arc<TaskControlBlock>, bool)> = Vec::new();
        for i in 2..4096 {
            if let Some(proc) = get_process(i) {
                let inner = proc.inner_exclusive_access();
                if inner.pgid == target_pgid {
                    let force_group_exit = if flag.contains(SignalFlags::SIGKILL) {
                        true
                    } else if let Some(signum) = flag.number() {
                        inner
                            .signal_hand
                            .exclusive_access()
                            .action(signum - 1)
                            .handler
                            == 0
                            && default_signal_terminates(flag)
                    } else {
                        false
                    };
                    inner.signal.exclusive_access().insert_pending(flag);
                    let tgid = proc.gettgid();
                    drop(inner);
                    matched_tasks.extend(
                        crate::process::registry::TID2TCB
                            .exclusive_access()
                            .values()
                            .filter(|task| task.gettgid() == tgid)
                            .cloned()
                            .map(|task| (task, force_group_exit)),
                    );
                }
            }
        }
        // 目标不存在
        if matched_tasks.is_empty() {
            return ESRCH.as_isize();
        }

        // 给进程组发信号
        for (task_arc, force_group_exit) in matched_tasks {
            let mut task_inner = task_arc.inner_exclusive_access();
            if force_group_exit {
                task_inner.term_signal = Some(flag.bits().trailing_zeros() as i32 + 1);
            }
            drop(task_inner);
            crate::process::wake_up_task(task_arc);
        }
        return 0;
    }

    panic!("sys_kill: should not reach here, pid={}", pid);
}
