use super::*;

pub fn sys_dup3(fd: usize, new_fd: usize, flags: usize) -> isize {
    const DUP3_ALLOWED_FLAGS: usize = O_CLOEXEC as usize;

    let task = current_task().unwrap();
    trace!("kernel:pid[{}] sys_dup3", task.getpid());
    if flags & !DUP3_ALLOWED_FLAGS != 0 {
        return EINVAL.as_isize();
    }
    if fd == new_fd {
        return EINVAL.as_isize();
    }
    let files = current_files();
    let mut inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }

    // 不能超过限制
    if new_fd >= current_nofile_limit().min(crate::process::FileDescriptorTable::DEFAULT_LIMIT) {
        return EBADF.as_isize();
    }

    if !ensure_fd_slots(&mut inner, new_fd + 1) {
        return EBADF.as_isize();
    }
    let file = Arc::clone(inner.fds[fd].file.as_ref().unwrap());
    let old_status = inner.fds[fd].status;
    let fd_flags = if flags & O_CLOEXEC as usize != 0 {
        FdFlags::CLOEXEC
    } else {
        FdFlags::empty()
    };
    inner.set_fd(new_fd, file, fd_flags, old_status);
    new_fd as isize
}
