use super::*;

pub fn sys_write(fd: usize, buf: *const u8, len: usize) -> isize {
    let mm = current_user_mm();
    // write(2) copies bytes from user space into the kernel/file.  The user
    // buffer only needs to be readable; requiring write permission rejects
    // valid string literals and other read-only mappings with EFAULT.
    if !prepare_user_read(&mm, buf as usize, len) {
        return EFAULT.as_isize();
    }
    let task = current_task().unwrap();
    let files = current_files();
    let inner = files.exclusive_access();
    info!(
        "pid[{}] [sys_write] ENTER fd={}, buf={:#x}, len={}",
        task.getpid(),
        fd,
        buf as usize,
        len
    );
    // 检查 FD 是否越界或未打开
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize(); // 注意引入正确的 EBADF 路径
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    //file.info_type();
    let status = inner.fds[fd].status;
    drop(inner);
    let is_sock = file.is_socket();
    let nonblock = (status & (O_NONBLOCK | O_NDELAY)) != 0;
    if !is_sock && !file.writable() {
        trace!("pid[{}] [sys_write] EBADF fd={} readable={} writable={}",
              task.getpid(), fd, file.readable(), file.writable());
        return EBADF.as_isize();
    }
    if is_sock && !file.writable() {
        if nonblock {
            return EAGAIN.as_isize();
        }
    }
    if let Some(err) = file.check_write_error() {
        return err.as_isize();
    }
    if (status & (O_NONBLOCK | O_NDELAY)) != 0 && !file.ready_to_write() {
        return EAGAIN.as_isize();
    }
    let nonblock = (status & (O_NONBLOCK | O_NDELAY)) != 0;
    let Some(user_buffer) = crate::mm::translated_user_buffer(&mm, buf, len) else {
        return EFAULT.as_isize();
    };

    let ax = if nonblock {
        match file.write_nonblock(user_buffer) {
            Ok(written) => written as isize,
            Err(err) => return err.as_isize(),
        }
    } else {
        file.write(user_buffer) as isize
    };
    if ax == 0 && len > 0 {
        if let Some(err) = file.check_write_error() {
            return err.as_isize();
        }
    }
    if ax == 0 && len > 0 {
        warn!(
            "pid[{}] [sys_write] FATAL: Underlying file returned 0 on write! fd={}",
            task.getpid(),
            fd
        );
    } else {
        info!("pid[{}] [sys_write] LEAVE written={}", task.getpid(), ax);
    }

    ax
}
