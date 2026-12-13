use super::*;

pub fn sys_pipe(pipe: *mut usize, flags: usize) -> isize {
    trace!("kernel:pid[{}] sys_pipe", current_task().unwrap().getpid());
    let supported_flags = O_CLOEXEC as usize | O_NONBLOCK;
    if flags & !supported_flags != 0 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let mm = current_user_mm();
    if !prepare_user_write(&mm, pipe as usize, core::mem::size_of::<[u32; 2]>()) {
        trace!(
            "kernel:pid[{}] sys_pipe error point: {:#x}",
            task.getpid(),
            pipe as usize
        );
        return EFAULT.as_isize();
    }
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
    // 释放锁，因为下面的write会访问用户锁
    drop(inner);
    // User ABI for pipe is int pipefd[2], i.e. two 32-bit entries.
    let pipe_u32 = pipe as *mut u32;
    if !try_translated_write(&mm, pipe_u32, read_fd as u32) {
        let mut inner = files.exclusive_access();
        inner.clear_fd(read_fd);
        inner.clear_fd(write_fd);
        return EFAULT.as_isize();
    }
    if !try_translated_write(&mm, unsafe { pipe_u32.add(1) }, write_fd as u32) {
        let mut inner = files.exclusive_access();
        inner.clear_fd(read_fd);
        inner.clear_fd(write_fd);
        return EFAULT.as_isize();
    }
    //warn!("pipe done");
    0
}
