use super::*;

pub fn sys_add_key(
    _type: *const u8,
    _desc: *const u8,
    _payload: *const u8,
    _plen: usize,
    _ringid: i32,
) -> isize {
    // 待实现
    ENOSYS.as_isize()
}
