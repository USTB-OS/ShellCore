use super::*;

// 系统调用号 148: getresuid
// 让用户态程序查询自己当前拥有的 RUID、EUID、SUID。
// 内核需要把查到的 Root UID (0) 写进用户态传入的指针里。
pub fn sys_getresuid(ruid_ptr: *mut u32, euid_ptr: *mut u32, suid_ptr: *mut u32) -> isize {
    // 获取当前进程的物理/虚拟内存翻译 Token
    let mm = current_user_mm();
    let root_uid: u32 = 0;
    if ruid_ptr as usize != 0 {
        translated_write(&mm, ruid_ptr, root_uid);
    }
    if euid_ptr as usize != 0 {
        translated_write(&mm, euid_ptr, root_uid);
    }
    if suid_ptr as usize != 0 {
        translated_write(&mm, suid_ptr, root_uid);
    }
    0
}
