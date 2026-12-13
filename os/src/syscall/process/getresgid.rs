use super::*;

pub fn sys_getresgid(gid_ptr: *mut u32, egid_ptr: *mut u32, sgid_ptr: *mut u32) -> isize {
    let task = current_task().unwrap();
    let cred = task.inner_exclusive_access().cred.clone();
    let mm = current_user_mm();
    let cred = cred.exclusive_access();

    if !gid_ptr.is_null() {
        if !try_translated_write(&mm, gid_ptr, cred.gid()) {
            return EFAULT.as_isize();
        }
    }
    if !egid_ptr.is_null() {
        if !try_translated_write(&mm, egid_ptr, cred.egid()) {
            return EFAULT.as_isize();
        }
    }
    if !sgid_ptr.is_null() {
        if !try_translated_write(&mm, sgid_ptr, cred.sgid()) {
            return EFAULT.as_isize();
        }
    }
    0
}
