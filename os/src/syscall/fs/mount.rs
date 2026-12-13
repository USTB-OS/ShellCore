use super::*;

/// 挂载，目前是伪实现
pub fn sys_mount(
    source: *const u8,
    target: *const u8,
    filesystemtype: *const u8,
    mountflags: u32,
) -> isize {
    let mm = current_user_mm();
    let source_str = normalize_leading_dot_path(if let Some(s) = try_translated_str(&mm, source) {
        s
    } else {
        return EFAULT.as_isize();
    });
    let target_str = normalize_leading_dot_path(if let Some(s) = try_translated_str(&mm, target) {
        s
    } else {
        return EFAULT.as_isize();
    });
    let filesystemtype_str = {
        if let Some(s) = try_translated_str(&mm, filesystemtype) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    return ENOSYS.as_isize();
}
