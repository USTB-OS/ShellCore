use super::*;

pub fn sys_getrlimit(resource: i32, old: *mut Rlimit64) -> isize {
    if old.is_null() {
        return EFAULT.as_isize();
    }
    sys_prlimit64(0, resource, core::ptr::null(), old)
}
