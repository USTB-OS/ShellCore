use super::*;

pub fn sys_readv(fd: usize, iov_ptr: usize, iovcnt: usize) -> isize {
    // 防止随机/恶意 iovcnt 导致死循环或 DOS
    const IOV_MAX: usize = 1024;
    let iovcnt = iovcnt.min(IOV_MAX);
    let mm = current_user_mm();
    let files = current_files();
    let inner = files.exclusive_access();
    // fd合法性检查
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    let nonblock = inner.fds[fd].status() & (O_NONBLOCK | O_NDELAY) != 0;
    drop(inner);

    if !file.readable() {
        return EBADF.as_isize();
    }

    let mut total_read = 0;
    //遍历数组
    for i in 0..iovcnt {
        let Some(iov_addr) = iov_ptr.checked_add(i * core::mem::size_of::<IoVec>()) else {
            return partial_io(total_read, EFAULT);
        };
        // 从虚拟地址解引
        let iovec: IoVec = {
            if let Ok(io) = read_user(&mm, iov_addr as *const IoVec) {
                io
            } else {
                return partial_io(total_read, EFAULT);
            }
        };
        if iovec.len == 0 {
            continue;
        }
        // 防止随机/恶意 iovec.len 导致堆分配溢出
        const IOV_BUF_MAX: usize = 1024 * 1024; // 1MB
        let iovec_len = iovec.len.min(IOV_BUF_MAX);
        // 写入缓冲区
        let Ok(user_buffer) = crate::mm::pin_user_writable(&mm, iovec.base as *mut u8, iovec_len)
        else {
            return partial_io(total_read, EFAULT);
        };
        let read_bytes = match file.read(user_buffer, nonblock || total_read != 0) {
            Ok(n) => n,
            Err(err) => return partial_io(total_read, err),
        };
        total_read += read_bytes;
        // 读到底了
        if read_bytes < iovec_len {
            break;
        }
    }

    total_read as isize
}
