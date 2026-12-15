use super::*;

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
        if let Ok(b) = read_user(&mm, set_ptr) {
            b
        } else {
            return EFAULT.as_isize();
        }
    };
    let target_set = SignalFlags::from_bits_truncate(target_set_bits as u64);

    let mut deadline_us: Option<usize> = None;
    if !timeout_ptr.is_null() {
        let timeout = {
            if let Ok(t) = read_user(&mm, timeout_ptr) {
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

        match task.take_matching_signal(target_set) {
            Ok(Some(si_signo)) => {
                if !info_ptr.is_null()
                    && write_user(
                        &mm,
                        info_ptr,
                        SigInfo {
                            si_signo,
                            ..SigInfo::default()
                        },
                    )
                    .is_err()
                {
                    return EFAULT.as_isize();
                }
                return si_signo as isize;
            }
            Err(err) => return err.as_isize(),
            Ok(None) => {}
        }
        if deadline_us.is_some_and(|deadline| get_time_us() >= deadline) {
            return EAGAIN.as_isize();
        }
        suspend_current_and_run_next();
    }
}
