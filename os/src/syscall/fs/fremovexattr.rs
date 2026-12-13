use super::*;

/// 移除，目前是伪实现
pub fn sys_fremovexattr(_fd: isize, _name: *const u8) -> isize {
    let name_str = if _name.is_null() {
        String::new()
    } else {
        let mm = current_user_mm();
        if let Ok(s) = read_user_string(&mm, _name, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    return ENOSYS.as_isize(); // 目前不支持扩展属性，直接返回成功
}
