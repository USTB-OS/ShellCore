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
        let status = inner.fds[fd].status();
        drop(inner);
        if !file.readable() {
            return EBADF.as_isize();
        }
        let nonblock = status & (O_NONBLOCK | O_NDELAY) != 0;
        let Ok(user_buffer) = crate::mm::pin_user_writable(&mm, buf as *mut u8, len) else {
            return EFAULT.as_isize();
        };
        file.read(user_buffer, nonblock)
            .map_or_else(|err| err.as_isize(), |n| n as isize)
    } else {
        EBADF.as_isize() // 文件描述符无效
    }
}
