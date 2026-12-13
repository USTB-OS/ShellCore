use super::*;

/// 获取当前时间
pub fn sys_get_time(ts: *mut TimeVal, _tz: usize) -> isize {
    if ts.is_null() {
        return EFAULT.as_isize();
    }
    // gettimeofday 返回自 Unix epoch 起的 CLOCK_REALTIME，而不是开机后的
    // CLOCK_MONOTONIC。两者混用会让两次 date +%s%3N 的差值接近整个 Unix
    // 时间戳（约 1.8e12 ms），并破坏 glibc 的日期换算。
    let total_ns = current_wallclock_ns();
    let sec = (total_ns / 1_000_000_000) as usize;
    let usec = ((total_ns % 1_000_000_000) / 1_000) as usize;
    let mm = current_user_mm();

    // 当前只校验可选的 timezone 输出地址，不保留页帧引用。
    if _tz != 0 && pin_user_writable(&mm, _tz as *mut u8, 8).is_err() {
        return EFAULT.as_isize();
    }

    let time_val = TimeVal { sec, usec };

    // 校验&写入
    if write_user(&mm, ts, time_val).is_err() {
        return EFAULT.as_isize();
    }
    0
}
