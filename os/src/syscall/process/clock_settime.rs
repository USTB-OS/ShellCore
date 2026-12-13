use super::*;

pub fn sys_clock_settime(which_clock: i32, tp: *const TimeSpec) -> isize {
    if tp.is_null() {
        return EFAULT.as_isize();
    }
    if which_clock != CLOCK_REALTIME as i32 {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let timespec = match try_translated_read(&mm, tp) {
        Some(ts) => ts,
        None => return EFAULT.as_isize(),
    };

    if timespec.tv_nsec >= 1_000_000_000 {
        return EINVAL.as_isize();
    }

    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    if cred.exclusive_access().euid() != 0 {
        return EPERM.as_isize();
    }

    let requested_ns = (timespec.tv_sec as i128)
        .saturating_mul(1_000_000_000)
        .saturating_add(timespec.tv_nsec as i128);

    #[cfg(all(target_arch = "loongarch64", board = "2k1000"))]
    if !crate::arch::timer::set_real_time_ns(requested_ns as u64) {
        warn!("2K1000 RTC write timed out; keeping the new time in software");
    }

    let base_ns = get_real_time_ns() as i128;
    let offset_ns = requested_ns.saturating_sub(base_ns);

    *CLOCK_REALTIME_OFFSET_NS.lock() = offset_ns;

    let mut state = CLOCK_ADJ_STATE.lock();
    state.status &= !STA_UNSYNC;
    if state.is_nano {
        state.status |= STA_NANO;
    } else {
        state.status &= !STA_NANO;
    }

    0
}
