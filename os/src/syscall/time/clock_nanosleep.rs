use super::*;

/// clock_nanosleep 系统调用 (RISC-V Linux #115)
/// glibc ≥2.34 的 sleep()/usleep()/nanosleep() 内部均通过此调用实现
/// 签名: int clock_nanosleep(clockid_t clockid, int flags,
///                           const struct timespec *request,
///                           struct timespec *remain);
/// - flags=0: 相对睡眠（request 为时长）
/// - flags=TIMER_ABSTIME(1): 绝对时间睡眠（request 为目标时刻）
pub fn sys_clock_nanosleep(
    clock_id: usize,
    flags: usize,
    request: *const TimeSpec,
    remain: *mut TimeSpec,
) -> isize {
    const TIMER_ABSTIME: usize = 1;
    // 仅支持 REALTIME 和 MONOTONIC 两种时钟
    if clock_id != CLOCK_REALTIME && clock_id != CLOCK_MONOTONIC {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let req_val = {
        if let Ok(ts) = read_user(&mm, request) {
            ts
        } else {
            return EFAULT.as_isize();
        }
    };

    // nsec 范围检查
    if req_val.tv_nsec >= 1_000_000_000 {
        return EINVAL.as_isize();
    }

    let request_ns = if let Some(ns) = req_val.checked_ns() {
        ns
    } else {
        return EINVAL.as_isize();
    };

    // 处理 TIMER_ABSTIME: request 是目标绝对时间点
    let (effective_req, effective_remain) = if flags == TIMER_ABSTIME {
        let Some(now_ns) = clock_now_ns(clock_id) else {
            return EINVAL.as_isize();
        };
        if request_ns <= now_ns {
            return 0; // 目标时间已过，立即返回
        }
        (
            TimeSpec::from_ns((request_ns - now_ns) as u128),
            core::ptr::null_mut(),
        )
    } else if flags != 0 {
        return EINVAL.as_isize(); // 不支持的 flags
    } else {
        // 相对时间，flags 等于 0 时 request 是睡眠时长
        (req_val, remain)
    };

    // 防止过长睡眠
    const MAX_SLEEP_SEC: usize = 20;
    if effective_req.tv_sec > MAX_SLEEP_SEC {
        return EINVAL.as_isize();
    }

    nanosleep_impl(&effective_req, effective_remain)
}
