use super::*;

pub fn sys_nanosleep(req: *const TimeSpec, rem: *mut TimeSpec) -> isize {
    let mm = current_user_mm();
    let req_val = {
        if let Some(ts) = try_translated_read(&mm, req) {
            ts
        } else {
            return EFAULT.as_isize();
        }
    };
    // nsec 范围检查
    if req_val.tv_nsec >= 1_000_000_000 {
        return EINVAL.as_isize();
    }
    // 防止过长睡眠
    const MAX_SLEEP_SEC: usize = 20;
    if req_val.tv_sec > MAX_SLEEP_SEC {
        return EINVAL.as_isize();
    }
    nanosleep_impl(&req_val, rem)
}
