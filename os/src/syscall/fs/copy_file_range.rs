use super::*;

/// copy_file_range syscall stub — not yet implemented.
/// Returns ENOSYS so LTP tests get a clear "not supported" rather than an
/// "unimplemented syscall" warning.
pub fn sys_copy_file_range(
    _fd_in: usize,
    _off_in: *mut i64,
    _fd_out: usize,
    _off_out: *mut i64,
    _len: usize,
    _flags: u32,
) -> isize {
    warn!("[kernel] sys_copy_file_range: not implemented");
    ENOSYS.as_isize()
}
