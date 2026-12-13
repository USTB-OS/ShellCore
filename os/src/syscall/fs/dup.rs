use super::*;

pub fn sys_dup(fd: usize) -> isize {
    trace!(
        "kernel:pid[{}] sys_dup fd = {}",
        current_task().unwrap().getpid(),
        fd
    );
    // warn!("kernel:pid[{}] sys_dup fd = {}", current_task().unwrap().process().pid.0, fd);
    let files = current_files();
    let mut inner = files.exclusive_access();
    // warn!("table len = {}", inner.fd_table.len());
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let new_fd = match inner.alloc_fd(current_nofile_limit()) {
        Some(fd) => fd,
        None => return EMFILE.as_isize(), //
    };
    // warn!("[kernel] sys_dup: new fd allocated: {}", new_fd);
    let file = Arc::clone(inner.fds[fd].file.as_ref().unwrap());
    let old_status = inner.fds[fd].status;
    inner.set_fd(new_fd, file, FdFlags::empty(), old_status);
    new_fd as isize
}
