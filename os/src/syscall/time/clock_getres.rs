use super::*;

pub fn sys_clock_getres(clock_id: usize, tp: *mut TimeSpec) -> isize {
    match clock_id {
        CLOCK_REALTIME | CLOCK_MONOTONIC | CLOCK_REALTIME_COARSE | CLOCK_MONOTONIC_COARSE => {}
        _ => return EINVAL.as_isize(),
    }
    if tp.is_null() {
        return 0;
    }
    let mm = current_user_mm();
    if write_user(
        &mm,
        tp,
        TimeSpec {
            tv_sec: 0,
            tv_nsec: 1,
        },
    ).is_err() {
        return EFAULT.as_isize();
    }
    0
}
