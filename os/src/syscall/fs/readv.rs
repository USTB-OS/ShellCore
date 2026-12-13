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
    drop(inner);

    if !file.readable() {
        return EBADF.as_isize();
    }

    let mut total_read = 0;
    //遍历数组
    for i in 0..iovcnt {
        let iov_addr = iov_ptr + i * core::mem::size_of::<IoVec>();
        // 从虚拟地址解引
        let iovec: IoVec = {
            if let Some(io) = try_translated_read(&mm, iov_addr as *const IoVec) {
                io
            } else {
                return EFAULT.as_isize();
            }
        };
        if iovec.len == 0 {
            continue;
        }
        // 防止随机/恶意 iovec.len 导致堆分配溢出
        const IOV_BUF_MAX: usize = 1024 * 1024; // 1MB
        let iovec_len = iovec.len.min(IOV_BUF_MAX);
        // 写入缓冲区
        let Some(user_buffer) =
            crate::mm::translated_user_buffer_mut(&mm, iovec.base as *mut u8, iovec_len)
        else {
            return if total_read == 0 {
                EFAULT.as_isize()
            } else {
                total_read as isize
            };
        };
        let read_bytes = file.read(user_buffer);
        if read_bytes == 0 && iovec_len > 0 {
            if let Some(err) = file.check_read_error() {
                return if total_read == 0 {
                    err.as_isize()
                } else {
                    total_read as isize
                };
            }
        }
        total_read += read_bytes;
        // 读到底了
        if read_bytes < iovec_len {
            break;
        }
    }

    total_read as isize
}
