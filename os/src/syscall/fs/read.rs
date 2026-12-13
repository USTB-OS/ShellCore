use super::*;

pub fn sys_read(fd: usize, buf: *const u8, len: usize) -> isize {
    trace!(
        "kernel:pid[{}] sys_read, aim fd = {}, buf = {:#x}, len = {}",
        current_task().unwrap().getpid(),
        fd,
        buf as usize,
        len
    );
    let mm = current_user_mm();
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if let Some(file) = &inner.fds[fd].file {
        let file = file.clone();
        let status = inner.fds[fd].status;
        drop(inner);
        let is_sock = file.is_socket();
        if !is_sock && !file.readable() {
            trace!("kernel:pid[{}] sys_read: EBADF fd={} readable={} writable={}",
                current_task().unwrap().getpid(), fd, file.readable(), file.writable());
            return EBADF.as_isize();
        }
        if is_sock && !file.readable() {
            if (status & (O_NONBLOCK | O_NDELAY)) != 0 {
                return EAGAIN.as_isize();
            }
        }
        if (status & (O_NONBLOCK | O_NDELAY)) != 0 && !file.ready_to_read() {
            return EAGAIN.as_isize();
        }
        let Some(user_buffer) = crate::mm::translated_user_buffer_mut(&mm, buf as *mut u8, len)
        else {
            return EFAULT.as_isize();
        };
        if let Some(pipe) = file.as_any().downcast_ref::<crate::fs::Pipe>() {
            return match pipe.read_for_syscall(user_buffer) {
                Ok(read) => read as isize,
                Err(err) => err.as_isize(),
            };
        }
        //file.info_type();
        let read = file.read(user_buffer);
        // 如果 read 返回 0 且 len > 0，检查是否有读错误
        // 当前实现有个问题，在读异常时重新检查，可能有竞态问题，
        // 后续应该改成让读直接带错误返回。
        if read == 0 && len > 0 {
            if let Some(err) = file.check_read_error() {
                return err.as_isize();
            }
        }
        read as isize
    } else {
        EBADF.as_isize() // 文件描述符无效
    }
}
