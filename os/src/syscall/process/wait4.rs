use super::*;

/// 等待子进程退出
pub fn sys_wait4(pid: i32, exit_code_ptr: *mut i32, options: usize) -> isize {
    loop {
        let task = current_task().unwrap();
        let proc = task.clone();
        let mut child_pid: usize = 0;
        let mut exit_code = -1;
        let mut has_match = false;
        let mut proc_inner = proc.inner_exclusive_access();
        let mut child_idx: Option<usize> = None;
        match pid {
            -1 => {
                has_match = !proc_inner.children.is_empty();
                for (idx, child) in proc_inner.children.iter().enumerate() {
                    if child.inner_exclusive_access().state == crate::task::TaskStatus::Zombie {
                        //warn!("[wait4] P{} found a zombie child P{} with exit code {}", proc.getpid(), child.getpid(), child.inner_exclusive_access().exit_code);
                        exit_code = child.inner_exclusive_access().exit_code;
                        child_pid = child.getpid();
                        child_idx = Some(idx);
                        break;
                    }
                }
            }
            0 => {
                for (idx, child) in proc_inner.children.iter().enumerate() {
                    let child_pgid = child.inner_exclusive_access().pgid;
                    if child_pgid == proc_inner.pgid {
                        has_match = true;
                        if child.inner_exclusive_access().state == crate::task::TaskStatus::Zombie {
                            //warn!("[wait4] P{} found a zombie child P{} with exit code {}", proc.getpid(), child.getpid(), child.inner_exclusive_access().exit_code);
                            exit_code = child.inner_exclusive_access().exit_code;
                            child_pid = child.getpid();
                            child_idx = Some(idx);
                            break;
                        }
                    }
                }
            }
            value if value > 0 => {
                for (idx, child) in proc_inner.children.iter().enumerate() {
                    if child.getpid() == value as usize {
                        has_match = true;
                        if child.inner_exclusive_access().state == crate::task::TaskStatus::Zombie {
                            //warn!("[wait4] P{} found a zombie child P{} with exit code {}", proc.getpid(), child.getpid(), child.inner_exclusive_access().exit_code);
                            exit_code = child.inner_exclusive_access().exit_code;
                            child_pid = child.getpid();
                            child_idx = Some(idx);
                            break;
                        }
                    }
                }
            }
            pid if pid < -1 => {
                if pid == i32::MIN {
                    return ESRCH.as_isize();
                }
                let target_pgid = (-pid) as usize;
                for (idx, child) in proc_inner.children.iter().enumerate() {
                    let child_pgid = child.inner_exclusive_access().pgid;
                    if child_pgid == target_pgid {
                        has_match = true;
                        if child.inner_exclusive_access().state == crate::task::TaskStatus::Zombie {
                            exit_code = child.inner_exclusive_access().exit_code;
                            child_pid = child.getpid();
                            child_idx = Some(idx);
                            break;
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
        //非阻塞或者没有找到符合条件的僵尸子进程的处理,区分不存在pid在子进程和存在但未退出两种情况
        if child_pid == 0 {
            if has_match == false {
                return ECHILD.as_isize(); // 没有任何匹配的子进程
            }
            if options & WNOHANG as usize != 0 {
                return 0;
            }
            drop(proc_inner);
            // 队列锁内再次检查条件，随后原子地入队并切换，防止子进程退出唤醒发生在入队之前。
            wait4_block_current(&proc, pid);
            continue;
        } else {
            //从父进程的孩子列表里摘除这个僵尸子进程
            let child = if let Some(idx) = child_idx {
                proc_inner.children.remove(idx)
            } else {
                panic!("sys_wait4: logic error, child_pid is set but child_idx is None?");
            };
            //println!("[wait4] P{} collected Zombie P{} (code: {})", proc.getpid(), child_pid, exit_code);
            if exit_code_ptr as usize != 0 {
                //warn!("[wait4] Writing exit code {} to user space for child P{}", exit_code, child_pid);
                let status = if exit_code >= 0 {
                    (exit_code & 0xff) << 8
                } else {
                    let signal = -exit_code;
                    let mut status = signal & 0x7f;
                    if signal == 8
                        || signal == 11
                        || signal == 4
                        || signal == 6
                        || signal == 24
                        || signal == 25
                        || signal == 31
                        || signal == 5
                    {
                        status |= 0x80;
                    }
                    status
                };
                drop(proc_inner);
                let mm = current_user_mm();
                //println!("[wait4] Writing exit code {} (status: {:#x}) to user space for child P{}", exit_code, status, child_pid);
                if !try_translated_write(&mm, exit_code_ptr, status) {
                    return EFAULT.as_isize();
                }
                //println!("[wait4] Wrote exit code {} (status: {:#x}) to user space for child P{}", exit_code, status, child_pid);
            }

            // 从全局进程表里删除这个子进程
            crate::process::remove_process(child_pid);
            return child_pid as isize;
        }
    }
    //warn!("sys_wait4 called with pid={}, options=0x{:x}", pid, options);
    /*  let task = current_task().unwrap();
    let proc = task.process();
    // 提前拿到当前进程的 pgid
    let current_pgid = proc.inner_exclusive_access().pgid;

    const WNOHANG: usize = 0x1;
    let nohang = (options & WNOHANG) != 0;//是否开启了非阻塞选项
    info!("[wait4] P{} waiting for PID/PGID: {}, options: {}", current_pgid, pid, options);
    let mut printed_info = false;

    loop {
        // 直接在锁内遍历
        let mut proc_inner = proc.inner_exclusive_access();

        if proc_inner.children.is_empty() {
            info!("[wait4] P{} has no children at all", current_pgid);
            return ECHILD.as_isize(); // 没有任何子进程
        }
        //是否找到匹配子进程
        let mut has_match = false;
        let mut zombie_child: Option<(usize, i32)> = None;
        for child in proc_inner.children.iter() {

            //判断是否pid匹配
            let child_pid = child.getpid();
            has_match = if pid == -1 {
                true
            } else if pid > 0 {
                child_pid == pid as usize
            } else {
                let child_pgid = child.inner_exclusive_access().pgid;
                if pid == 0 {
                    child_pgid == current_pgid
                } else {
                    child_pgid == (-pid) as usize
                }
            };

            //若没有则继续找下一个孩子
            if !has_match {
                continue;
            }

            has_match = true;
            let child_inner = child.inner_exclusive_access();
            if child_inner.is_zombie() {
                warn!("[wait4] P{} found a zombie child P{} with exit code {}", current_pgid, child_pid, child_inner.exit_code);
                zombie_child = Some((child_pid, child_inner.exit_code));
                break;
            }
        }

        // 1. 检查是否存在符合要求的子进程
        if !has_match {
            info!("[wait4] P{} has no matching children for filter {}", current_pgid, pid);
            return ECHILD.as_isize(); // 真的是一个匹配的都没有，才返回 ECHILD
        }

        // 2. 判断该匹配的子进程是否已经是僵尸了，如果是僵尸了就收尸退出；如果不是僵尸了就睡眠等待
        if let Some((zombie_pid, exit_code)) = zombie_child {
            if let Some(idx) = proc_inner.children.iter().position(|child| child.getpid() == zombie_pid) {
                let child = proc_inner.children.remove(idx);
                let child_pid = child.getpid();

                info!("[wait4] P{} collected Zombie P{} (code: {})", current_pgid, child_pid, exit_code);
                // 组装状态码
                let status = (exit_code & 0xff) << 8;
                if exit_code_ptr as usize != 0 {
                    if !try_translated_write(proc_inner.memory_set.token(), exit_code_ptr, status) {
                        return EFAULT.as_isize();
                    }
                }
                drop(proc_inner);
                // 从全局进程表里删除
                crate::process::remove_process(child_pid);
                return child_pid as isize;
            }
        }

        if nohang {
            return 0; // 没有僵尸孩子但开启了非阻塞选项，直接返回 0
        }
        if !printed_info {
            info!("[wait4] P{}'s target(s) still alive, sleeping...", current_pgid);
            printed_info = true;
        }
        drop(proc_inner);
        suspend_current_and_run_next();
    }
     /*
        else{
            // B. 孩子还活着，睡眠等待
            info!("[wait4] P{}'s target(s) still alive, sleeping...", current_pgid);
            // 新增：检查是否被信号打断
            let task_inner = task.inner_exclusive_access();
            let pending = task_inner.signals.bits() & !task_inner.signal_mask.bits();
                info!("[wait4] Interrupted by signal! Returning EINTR.");
                return -4; // -4 对应 EINTR (Interrupted system call)
            }
            return child_pid as isize;
            let mut count = 0;
            loop{
                // 继续睡眠等待，直到被调度器唤醒
                suspend_current_and_run_next();

                let children_snapshot = {
                    let proc_inner = proc.inner_exclusive_access();
                    proc_inner.children.clone()
                };
                let mut zombie_child: Option<(usize, i32)> = None;
                for child in children_snapshot.iter() {
                    let child_pid = child.getpid();
                    let matches = if pid == -1 {
                        true
                    } else if pid > 0 {
                        child_pid == pid as usize
                    } else {
                        let child_pgid = child.inner_exclusive_access().pgid;
                        if pid == 0 {
                            child_pgid == current_pgid
                        } else {
                            child_pgid == (-pid) as usize
                        }
                    };
                    if !matches {
                        continue;
                    }
                    let child_inner = child.inner_exclusive_access();
                    if child_inner.is_zombie() {
                        zombie_child = Some((child_pid, child_inner.exit_code));
                        break;
                    }
                }
                if let Some((zombie_pid, exit_code)) = zombie_child {
                    let mut proc_inner = proc.inner_exclusive_access();
                    if let Some(idx) = proc_inner.children.iter().position(|child| child.getpid() == zombie_pid) {
                        // 收尸成功，拿到孩子的 PID 和退出码
                        let child = proc_inner.children.remove(idx);
                        let child_pid = child.getpid();

                        info!("[wait4] P{} collected Zombie P{} (code: {}) after waking up", current_pgid, child_pid, exit_code);
                        // 组装状态码
                        let status = (exit_code & 0xff) << 8;
                        if exit_code_ptr as usize != 0 {
                            *translated_refmut(proc_inner.memory_set.token(), exit_code_ptr) = status;
                        }

                        return child_pid as isize;
                    }
                }
        }
    } */ */
}
