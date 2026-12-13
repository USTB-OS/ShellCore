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

    drop(inner);

    // 缓冲区
    let mut buffer = [0u8; 4096];
    let mut total_transferred = 0;

    while total_transferred < count {
        let remain = count - total_transferred;
        let read_len = remain.min(buffer.len());
        let read_slice = unsafe { core::slice::from_raw_parts_mut(buffer.as_mut_ptr(), read_len) };
        let user_buf = unsafe { UserBuffer::from_kernel_slice(read_slice) };
        let read_bytes = in_file.read(user_buf);
        if read_bytes == 0 {
            break; // 读到底了
        }

        let mut written_so_far = 0;
        while written_so_far < read_bytes {
            let write_len = read_bytes - written_so_far;

            let write_slice = unsafe {
                core::slice::from_raw_parts_mut(buffer.as_mut_ptr().add(written_so_far), write_len)
            };
            let w_user_buf = unsafe { UserBuffer::from_kernel_slice(write_slice) };

            let write_bytes = out_file.write(w_user_buf);
            if write_bytes == 0 {
                if total_transferred == 0 {
                    return EBADF.as_isize();
                } else {
                    break;
                }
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
