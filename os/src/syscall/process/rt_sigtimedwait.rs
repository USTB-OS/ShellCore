use super::*;

/// ！！！目前的实现似乎始终超时，相关内容待人工重写！！！
///
/// **系统调用：rt_sigtimedwait (0x81)**
///
/// ### 功能描述
/// 同步地等待并消费信号。进程会阻塞直到 `set` 中的信号集有信号发生，或达到 `timeout`。
/// 与异步信号处理（Signal Handler）不同，此函数会**直接从进程的挂起位图中移除信号**，
/// 使得该信号不再触发后续的异步处理逻辑。
///
/// ### 参数说明
/// - `set_ptr`:   用户态指针，指向目标信号集位图（SigSet）。
/// - `info_ptr`:  用户态指针，用于存储捕获到的信号详细信息（SigInfo）。
/// - `timeout_ptr`: 用户态指针，指向超时时间结构体（TimeSpec）。若为 null 则无限期等待。
/// - `sigsetsize`: 信号集结构的大小，Linux 下 x，86_64/riscv64 通常要求为 8 字节。
///
/// ### 返回值
/// - 成功：返回被捕获的信号编号（正数）。
/// - 失败：返回错误码（负数），如 `EAGAIN` (超时) 或 `EINVAL` (参数非法)。
pub fn sys_rt_sigtimedwait(
    set_ptr: *const usize,
    info_ptr: *mut SigInfo,
    timeout_ptr: *const TimeSpec,
    sigsetsize: usize,
) -> isize {
    let mm = current_user_mm();

    if sigsetsize != 8 {
        return Errno::EINVAL.as_isize();
    }

    let target_set_bits = {
        if let Some(b) = try_translated_read(&mm, set_ptr) {
            b
        } else {
            return EFAULT.as_isize();
        }
    };
    let target_set = SignalFlags::from_bits_truncate(target_set_bits as u64);

    let mut deadline_us: Option<usize> = None;
    if !timeout_ptr.is_null() {
        let timeout = {
            if let Some(t) = try_translated_read(&mm, timeout_ptr) {
                t
            } else {
                return EFAULT.as_isize();
            }
        };
        if timeout.tv_sec == 0 && timeout.tv_nsec == 0 {
            deadline_us = Some(0); // 纯轮询，立刻超时
        } else {
            let current_us = get_time_us();
            let wait_us = (timeout.tv_sec as usize) * 1_000_000 + (timeout.tv_nsec as usize) / 1000;
            deadline_us = Some(current_us + wait_us);
        }
    }

    loop {
        let task = current_task().unwrap();

        // --- 第一阶段：消费信号 ---
        {
            let (thread_pending, blocked, signal) = {
                let inner = task.inner_exclusive_access();
                (inner.pending.flags(), inner.blocked, inner.signal.clone())
            };
            let shared_pending = signal.exclusive_access().pending_flags();
            let pending = thread_pending | shared_pending;
            let intersection = pending & target_set;

            if !intersection.is_empty() {
                // 命中了！提取最小的那个信号
                let sig_bit = intersection.bits().trailing_zeros();
                let sig_num = (sig_bit + 1) as i32;
                let sig_flag = SignalFlags::from_bits(1 << sig_bit).unwrap();

                // 同步拿走，避免进入异步 handler
                if thread_pending.contains(sig_flag) {
                    task.inner_exclusive_access().pending.remove(sig_flag);
                } else {
                    signal.exclusive_access().remove_pending(sig_flag);
                }

                // 写回 info
                if !info_ptr.is_null() {
                    if !try_translated_write(
                        &mm,
                        info_ptr,
                        SigInfo {
                            si_signo: sig_num,
                            si_errno: 0,
                            si_code: 0,
                            _pad0: 0,
                            si_pid: 0,
                            si_uid: 0,
                            si_status: 0,
                            _pad1: 0,
                            _pad: [0; 12],
                        },
                    ) {
                        return EFAULT.as_isize();
                    }
                }
                return sig_num as isize;
            }

            // 【新增】：如果在等待期间收到了非目标集合中且未屏蔽的信号
            // 则应当中断等待并返回 EINTR，给外层 trap_handler 执行收尸（call_user_signal_handler）的机会。
            let unmasked_pending = pending.bits() & !blocked.bits();
            let unmaskable = pending.bits() & ((1 << 8) | (1 << 18));
            if (unmasked_pending | unmaskable) != 0 {
                return Errno::EINTR.as_isize();
            }
        }

        if let Some(deadline) = deadline_us {
            // 【带超时的等待】
            let current_us = get_time_us();
            if current_us >= deadline {
                return Errno::EAGAIN.as_isize();
            }

            suspend_current_and_run_next();
        } else {
            suspend_current_and_run_next();
            /*
            let sig_queue_guard = SIGNAL_WAIT_QUEUE.lock();
            current_task_to_sleep(sig_queue_guard);
             */
        }
    }
}
