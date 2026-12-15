use super::*;

pub fn sys_clock_gettime(clock_id: usize, tp: *mut TimeSpec) -> isize {
    //warn!("kernel: sys_clock_gettime: clock_id={}, tp=0x{:x}", clock_id, tp as usize);
    if tp as usize == 0 {
        return EFAULT.as_isize();
    }
    let Some(now) = clock_now_ns(clock_id) else {
        return EINVAL.as_isize();
    };
    let mm = current_user_mm();
    let time_spec = TimeSpec::from_ns(now as u128);
    if write_user(&mm, tp, time_spec).is_err() {
        return EFAULT.as_isize();
    }
    0
}
