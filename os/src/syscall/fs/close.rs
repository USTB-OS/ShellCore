use super::*;

pub fn sys_close(fd: usize) -> isize {
    let task = current_task().unwrap();
    info!("kernel:pid[{}] sys_close, aim fd = {}", task.getpid(), fd);
    let files = current_files();
    let mut inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file_to_close = inner.fds[fd].file.take();
    inner.clear_fd(fd);
    drop(inner);
    drop(file_to_close);
    0
}
