use super::*;

pub fn sys_writev(fd: usize, iov_ptr: usize, iovcnt: usize) -> isize {
    // 参数合法性检查
    const IOV_MAX: usize = 1024;
    const WRITEV_CHUNK_MAX: usize = 1024 * 1024;
    if iovcnt > IOV_MAX {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = current_files();
    let inner = files.exclusive_access();
    info!(
        "pid[{}] [sys_writev] ENTER fd={}, iov_ptr={:#x}, iovcnt={}",
        task.getpid(),
        fd,
        iov_ptr,
        iovcnt
    );
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();

    let status = inner.fds[fd].status();
    drop(inner);
    if !file.writable() {
        return EBADF.as_isize();
    }
    let flags = crate::fs::OpenFlags::from_bits_truncate(status as u32);
    let mut total_written = 0;
    for i in 0..iovcnt {
        let Some(iov_offset) = i.checked_mul(core::mem::size_of::<IoVec>()) else {
            return partial_io(total_written, EFAULT);
        };
        let Some(iov_addr) = iov_ptr.checked_add(iov_offset) else {
            return partial_io(total_written, EFAULT);
        };
        let iovec: IoVec = {
            if let Ok(io) = read_user(&mm, iov_addr as *const IoVec) {
                io
            } else {
                return partial_io(total_written, EFAULT);
            }
        };
        if iovec.len == 0 {
            continue;
        }
        // 首次写入之前校验整个 iovec。单块写入直接复用已固定的页。
        let Ok(buffer) = pin_user_readable(&mm, iovec.base as *const u8, iovec.len) else {
            return partial_io(total_written, EFAULT);
        };
        // 大范围预检后立即释放，避免在阻塞写入时一直持有整段页帧。
        let mut single_chunk = (iovec.len <= WRITEV_CHUNK_MAX).then_some(buffer);
        let mut written_in_iov = 0usize;
        while written_in_iov < iovec.len {
            let chunk_len = (iovec.len - written_in_iov).min(WRITEV_CHUNK_MAX);
            let Some(chunk_base) = iovec.base.checked_add(written_in_iov) else {
                return partial_io(total_written, EFAULT);
            };
            let user_buffer = if let Some(buffer) = single_chunk.take() {
                buffer
            } else {
                let Ok(buffer) = pin_user_readable(&mm, chunk_base as *const u8, chunk_len) else {
                    return partial_io(total_written, EFAULT);
                };
                buffer
            };
            let written = match file.write(user_buffer, flags) {
                Ok(n) => n,
                Err(err) => return partial_io(total_written, err),
            };
            total_written += written;
            written_in_iov += written;
            if written < chunk_len {
                return total_written as isize;
            }
        }
    }
    info!(
        "pid[{}] [sys_writev] LEAVE total_written={}",
        task.getpid(),
        total_written
    );
    total_written as isize
}
