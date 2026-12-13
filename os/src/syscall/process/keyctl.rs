use super::*;

pub fn sys_keyctl(
    _operation: i32,
    _arg2: usize,
    _arg3: usize,
    _arg4: usize,
    _arg5: usize,
) -> isize {
    ENOSYS.as_isize()
}
