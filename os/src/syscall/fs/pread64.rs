use super::*;

pub fn sys_pread64(fd: usize, buf: *mut u8, count: usize, offset: usize) -> isize {
    let mm = current_user_mm();
    let task = current_task().unwrap();
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if let Some(file) = &inner.fds[fd].file {
        let file = file.clone();
        drop(inner);
        if !file.readable() {
            return EBADF.as_isize();
        }
        if (offset as isize) < 0 {
            return EINVAL.as_isize();
        }
        trace!(
            "kernel:pid[{}] sys_pread64: fd={}, count={}, offset={}",
            task.getpid(),
            fd,
            count,
            offset
        );
        let Ok(user_buffer) = crate::mm::pin_user_writable(&mm, buf, count) else {
            return EFAULT.as_isize();
        };
        file.read_at(offset, user_buffer)
            .map_or_else(|err| err.as_isize(), |n| n as isize)
    } else {
        EBADF.as_isize()
    }
}
