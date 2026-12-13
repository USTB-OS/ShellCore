use super::*;

pub fn sys_splice(
    fd_in: usize,
    off_in: *mut i64,
    fd_out: usize,
    off_out: *mut i64,
    len: usize,
    flags: u32,
) -> isize {
    warn!(
        "fd_in , off_in , fd_out , off_out , len , flags : {} {} {} {} {} {}",
        fd_in, off_in as usize, fd_out, off_out as usize, len, flags
    );
    const SPLICE_F_MOVE: u32 = 0x01;
    const SPLICE_F_NONBLOCK: u32 = 0x02;
    const SPLICE_F_MORE: u32 = 0x04;
    const SPLICE_F_GIFT: u32 = 0x08;
    const SPLICE_FLAGS_MASK: u32 =
        SPLICE_F_MOVE | SPLICE_F_NONBLOCK | SPLICE_F_MORE | SPLICE_F_GIFT;
    const SPLICE_CHUNK: usize = 64 * 1024;
    //无效的flag
    if (flags & !SPLICE_FLAGS_MASK) != 0 {
        return EINVAL.as_isize();
    }
    if len == 0 {
        return 0;
    }

    let task = match current_task() {
        Some(t) => t,
        None => return ENOSYS.as_isize(),
    };
    let mm = current_user_mm();
    drop(task);

    let files = current_files();
    let inner = files.exclusive_access();
    if fd_in >= inner.fds.len() || fd_out >= inner.fds.len() {
        return EBADF.as_isize();
    }
    //获取输入输出文件和状态
    let fd_in_entry = &inner.fds[fd_in];
    let file_in = match fd_in_entry.file.as_ref() {
        Some(f) => f.clone(),
        None => return EBADF.as_isize(),
    };
    let fd_in_status = fd_in_entry.status;

    let fd_out_entry = &inner.fds[fd_out];
    let file_out = match fd_out_entry.file.as_ref() {
        Some(f) => f.clone(),
        None => return EBADF.as_isize(),
    };
    let fd_out_status = fd_out_entry.status;
    drop(inner);

    if !file_in.readable() || !file_out.writable() {
        return EBADF.as_isize();
    }
    //判断是否有一方为管道
    let in_is_pipe = (file_in.get_stat().mode & S_IFMT) == crate::fs::S_IFIFO;
    let out_is_pipe = (file_out.get_stat().mode & S_IFMT) == crate::fs::S_IFIFO;

    // Linux splice requires at least one endpoint to be a pipe.
    if !in_is_pipe && !out_is_pipe {
        return EINVAL.as_isize();
    }
    // Pipe endpoints cannot use explicit offsets.
    if in_is_pipe && !off_in.is_null() {
        return EINVAL.as_isize();
    }
    if out_is_pipe && !off_out.is_null() {
        return EINVAL.as_isize();
    }
    //判断是否要非阻塞
    let nonblock = (flags & SPLICE_F_NONBLOCK) != 0
        || (fd_in_status & (O_NONBLOCK | O_NDELAY)) != 0
        || (fd_out_status & (O_NONBLOCK | O_NDELAY)) != 0;
    //提取偏移量
    let mut in_off = if off_in.is_null() {
        None
    } else {
        match try_translated_read(&mm, off_in as *const i64) {
            Some(v) if v >= 0 => Some(v as usize),
            Some(_) => return EINVAL.as_isize(),
            None => return EFAULT.as_isize(),
        }
    };
    let mut out_off = if off_out.is_null() {
        None
    } else {
        match try_translated_read(&mm, off_out as *const i64) {
            Some(v) if v >= 0 => Some(v as usize),
            Some(_) => return EINVAL.as_isize(),
            None => return EFAULT.as_isize(),
        }
    };
    //开始写入
    let mut total = 0usize;
    while total < len {
        //剩余未读入的长度，创造缓冲区
        let chunk = (len - total).min(SPLICE_CHUNK);
        let mut kbuf = vec![0u8; chunk];
        let read_slice = unsafe { core::slice::from_raw_parts_mut(kbuf.as_mut_ptr(), chunk) };
        let read_buf = unsafe { UserBuffer::from_kernel_slice(read_slice) };
        //如果输入是非阻塞的且当前没有数据可读，立即返回
        if nonblock && !file_in.ready_to_read() {
            return if total == 0 {
                EAGAIN.as_isize()
            } else {
                total as isize
            };
        }

        let read_bytes = match in_off {
            Some(off) => {
                let n = file_in.read_at(off, read_buf);
                in_off = in_off.map(|v| v + n);
                n
            }
            None => file_in.read(read_buf),
        };

        if read_bytes == 0 {
            break;
        }

        let mut wrote = 0usize;
        while wrote < read_bytes {
            if nonblock && !file_out.ready_to_write() {
                return if total == 0 {
                    EAGAIN.as_isize()
                } else {
                    total as isize
                };
            }

            let write_slice = unsafe {
                core::slice::from_raw_parts_mut(kbuf.as_mut_ptr().add(wrote), read_bytes - wrote)
            };
            let write_buf = unsafe { UserBuffer::from_kernel_slice(write_slice) };

            let n = match out_off {
                Some(off) => {
                    let n = file_out.write_at(off, write_buf);
                    out_off = out_off.map(|v| v + n);
                    n
                }
                None => file_out.write(write_buf),
            };

            if n == 0 {
                if let Some(err) = file_out.check_write_error() {
                    return if total == 0 {
                        err.as_isize()
                    } else {
                        total as isize
                    };
                }
                break;
            }

            wrote += n;
        }

        total += wrote;
        if wrote < read_bytes {
            break;
        }
    }

    if let Some(v) = in_off {
        if !try_translated_write(&mm, off_in, v as i64) {
            return if total == 0 {
                EFAULT.as_isize()
            } else {
                total as isize
            };
        }
    }
    if let Some(v) = out_off {
        if !try_translated_write(&mm, off_out, v as i64) {
            return if total == 0 {
                EFAULT.as_isize()
            } else {
                total as isize
            };
        }
    }

    //返回总共写入的字节数
    total as isize
}
