use super::*;

pub fn sys_setrlimit(resource: i32, new: *const Rlimit64) -> isize {
    if new.is_null() {
        return EFAULT.as_isize();
    }
    sys_prlimit64(0, resource, new, core::ptr::null_mut())
}
