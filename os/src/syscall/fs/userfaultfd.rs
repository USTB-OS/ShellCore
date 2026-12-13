use super::*;

pub fn sys_userfaultfd(_flags: i32) -> isize {
    // 需要 root 权限 (CAP_SYS_PTRACE)
    if current_euid() != 0 {
        return EPERM.as_isize();
    }

    let files = current_files();
    let mut inner = files.exclusive_access();
    let fd = match inner.alloc_fd(current_nofile_limit()) {
        Some(fd) => fd,
        None => return EMFILE.as_isize(),
    };
    inner.set_fd(
        fd,
        Arc::new(UserPageFaultInfo::new((_flags as usize & O_NONBLOCK) != 0)),
        FdFlags::from_bits_truncate(_flags as usize),
        0,
    );
    fd as isize
}
