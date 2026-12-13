use super::*;

/// 取消挂载，目前是伪实现
pub fn sys_umount(target: *const u8) -> isize {
    let mm = current_user_mm();
    let target_str = normalize_leading_dot_path(if let Ok(s) = read_user_string(&mm, target, USER_STRING_MAX_LEN) {
        s
    } else {
        return EFAULT.as_isize();
    });
    return ENOSYS.as_isize();
}
