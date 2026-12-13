use super::*;

// 系统调用号 148: getresuid
// 让用户态程序查询自己当前拥有的 RUID、EUID、SUID。
// 内核需要把查到的 Root UID (0) 写进用户态传入的指针里。
pub fn sys_getresuid(ruid_ptr: *mut u32, euid_ptr: *mut u32, suid_ptr: *mut u32) -> isize {
    let mm = current_user_mm();
    for ptr in [ruid_ptr, euid_ptr, suid_ptr] {
        if !ptr.is_null() && write_user(&mm, ptr, 0u32).is_err() {
            return EFAULT.as_isize();
        }
    }
    0
}
