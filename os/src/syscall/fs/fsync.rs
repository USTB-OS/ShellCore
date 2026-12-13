use super::*;

/// fsync: accept the writeback request and let the writeback worker persist
/// dirty cache pages asynchronously.
///
/// This intentionally implements writeback-only rather than POSIX durability
/// semantics.  In particular, a successful return does not mean the device
/// has completed a flush.  It avoids serializing Cargo's SQLite cache commits
/// behind a global page-cache scan while preserving EBADF for invalid fds.
pub fn sys_fsync(fd: usize) -> isize {
    if !fd_is_open(fd) {
        return EBADF.as_isize();
    }
    0
}
