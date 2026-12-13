use super::*;

pub fn sys_clock_gettime(clock_id: usize, tp: *mut TimeSpec) -> isize {
    //warn!("kernel: sys_clock_gettime: clock_id={}, tp=0x{:x}", clock_id, tp as usize);
    if tp as usize == 0 {
        return EFAULT.as_isize();
    }
    let (sec, nsec) = match clock_id {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE => {
            let total_ns = current_wallclock_ns() as usize;
            (total_ns / 1_000_000_000, total_ns % 1_000_000_000)
        }
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_COARSE => {
            // 默认：返回系统运行时间 (Uptime)
            let total_us = get_time_us();
            (total_us / 1_000_000, (total_us % 1_000_000) * 1_000)
        }
        _ => return EINVAL.as_isize(),
    };
    let mm = current_user_mm();
    let mut time_spec = {
        if let Some(ts) = try_translated_read(&mm, tp) {
            ts
        } else {
            return EFAULT.as_isize();
        }
    };

    time_spec.tv_sec = sec;
    time_spec.tv_nsec = nsec;
    if !try_translated_write(&mm, tp, time_spec) {
        return EFAULT.as_isize();
    }
    0
}
