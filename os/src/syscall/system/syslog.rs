use super::*;

pub fn sys_syslog(_type_: usize, _buf: usize, _len: usize) -> isize {
    ENOSYS.as_isize()
}
