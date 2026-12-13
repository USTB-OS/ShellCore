use super::*;

pub fn sys_times(tms_ptr: *mut usize) -> isize {
    //warn!("[kernel] sys_times called with tms_ptr=0x{:x}", tms_ptr as usize);
    let mm = current_user_mm();
    // 暂时伪实现，写0
    let tms_val = Tms {
        tms_utime: 0,
        tms_stime: 0,
        tms_cutime: 0,
        tms_cstime: 0,
    };
    if !try_translated_write(&mm, tms_ptr as *mut Tms, tms_val) {
        return EFAULT.as_isize();
    }
    let current_ms = get_time_ms();
    current_ms as isize
}
