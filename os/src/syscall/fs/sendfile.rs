use super::*;

pub fn sys_sendfile(out_fd: usize, in_fd: usize, _offset_ptr: usize, count: usize) -> isize {
    trace!(
        "kernel:pid[{}] sys_sendfile: out_fd={}, in_fd={}, count={}",
        current_task().unwrap().getpid(),
        out_fd,
        in_fd,
        count
    );
    let task = current_task().unwrap();
    let files = current_files();
    let inner = files.exclusive_access();
    // 文件描述符合法性检查
    if out_fd >= inner.fds.len() || in_fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    let out_file = match &inner.fds[out_fd].file {
        Some(file) => file.clone(),
        None => return EBADF.as_isize(),
    };
    let in_file = match &inner.fds[in_fd].file {
        Some(file) => file.clone(),
        None => return EBADF.as_isize(),
    };
    if !out_file.writable() || !in_file.readable() {
        return EBADF.as_isize();
    }
    // For pipe-based shell pipelines, use userspace read/write fallback.
    // The fallback is slower but avoids multicore stalls from long in-kernel transfers.
    let out_mode = out_file.get_stat().mode & 0o170000;
    let in_mode = in_file.get_stat().mode & 0o170000;
    if out_mode == 0o010000 || in_mode == 0o010000 {
        return ENOSYS.as_isize();
    }

    let read_nonblock = inner.fds[in_fd].status() & (O_NONBLOCK | O_NDELAY) != 0;
    let write_flags = crate::fs::OpenFlags::from_bits_truncate(inner.fds[out_fd].status() as u32);
    drop(inner);

    // 缓冲区
    let mut buffer = [0u8; 4096];
    let mut total_transferred = 0;

    while total_transferred < count {
        let remain = count - total_transferred;
        let read_len = remain.min(buffer.len());
        let user_buf = unsafe { UserBuffer::from_kernel_slice(&mut buffer[..read_len]) };
        let read_bytes = match in_file.read(user_buf, read_nonblock) {
            Ok(n) => n,
            Err(err) => return partial_io(total_transferred, err),
        };
        if read_bytes == 0 {
            break; // 读到底了
        }

        let mut written_so_far = 0;
        while written_so_far < read_bytes {
            let w_user_buf = unsafe {
                UserBuffer::from_kernel_slice(&mut buffer[written_so_far..read_bytes])
            };
            let write_bytes = match out_file.write(w_user_buf, write_flags) {
                Ok(n) => n,
                Err(err) => return partial_io(total_transferred + written_so_far, err),
            };
            if write_bytes == 0 {
                return partial_io(total_transferred + written_so_far, EIO);
            }
            written_so_far += write_bytes;
        }

        total_transferred += written_so_far;
    }

    trace!(
        "kernel:pid[{}] sys_sendfile: transferred={}",
        task.getpid(),
        total_transferred
    );
    total_transferred as isize
}
