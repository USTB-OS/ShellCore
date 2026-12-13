use super::*;

/// fdatasync currently has the same writeback-only policy as fsync.
pub fn sys_fdatasync(fd: usize) -> isize {
    sys_fsync(fd)
}
