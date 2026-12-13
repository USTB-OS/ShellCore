use super::*;

pub fn sys_request_key(
    _type: *const u8,
    _desc: *const u8,
    _callout_info: *const u8,
    _ringid: i32,
) -> isize {
    // 待实现
    ENOSYS.as_isize()
}
