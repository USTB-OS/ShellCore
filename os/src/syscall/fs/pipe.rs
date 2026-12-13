use super::*;
use zerocopy::IntoBytes;

pub fn sys_pipe(pipe: *mut usize, flags: usize) -> isize {
    trace!("kernel:pid[{}] sys_pipe", current_task().unwrap().getpid());
    let supported_flags = O_CLOEXEC as usize | O_NONBLOCK;
    if flags & !supported_flags != 0 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let mm = current_user_mm();
    // pipefd 是两个 32 位整数。分配 fd 前固定所有输出页，避免写回时再次查页表。
    let Ok(mut output) = pin_user_writable(&mm, pipe.cast(), core::mem::size_of::<[u32; 2]>())
    else {
        return EFAULT.as_isize();
    };
    let files = current_files();
    let mut inner = files.exclusive_access();
    let (pipe_read, pipe_write) = make_pipe();
    let read_fd = match inner.alloc_fd(current_nofile_limit()) {
        Some(fd) => fd,
        None => return EMFILE.as_isize(), //
    };
    trace!(
        "kernel:pid[{}] sys_pipe: allocated read_fd={}",
        task.getpid(),
        read_fd
    );
    let fd_flags = if flags & O_CLOEXEC as usize != 0 {
        FdFlags::CLOEXEC
    } else {
        FdFlags::empty()
    };
    let status_flags = flags & O_NONBLOCK;
    inner.set_fd(read_fd, pipe_read, fd_flags, status_flags);
    let write_fd = match inner.alloc_fd(current_nofile_limit()) {
        Some(fd) => fd,
        None => {
            inner.clear_fd(read_fd);
            return EMFILE.as_isize();
        }
    };
    inner.set_fd(
        write_fd,
        pipe_write,
        fd_flags,
        O_WRONLY as usize | status_flags,
    );
    // 诊断：打印管道 fd 分配
    trace!(
        "kernel:pid[{}] sys_pipe: allocated write_fd={}",
        task.getpid(),
        write_fd
    );
    drop(inner);
    output.write([read_fd as u32, write_fd as u32].as_bytes());
    0
}
