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
    //file.info_type();
    let status = inner.fds[fd].status;
    drop(inner);
    if !file.writable() {
        return EBADF.as_isize();
    }
    if let Some(err) = file.check_write_error() {
        return err.as_isize();
    }
    let nonblock = (status & (O_NONBLOCK | O_NDELAY)) != 0;
    let mut total_written = 0;
    for i in 0..iovcnt {
        let Some(iov_offset) = i.checked_mul(core::mem::size_of::<IoVec>()) else {
            return if total_written == 0 {
                EFAULT.as_isize()
            } else {
                total_written as isize
            };
        };
        let Some(iov_addr) = iov_ptr.checked_add(iov_offset) else {
            return if total_written == 0 {
                EFAULT.as_isize()
            } else {
                total_written as isize
            };
        };
        let iovec: IoVec = {
            if let Ok(io) = read_user(&mm, iov_addr as *const IoVec) {
                io
            } else {
                return if total_written == 0 {
                    EFAULT.as_isize()
                } else {
                    total_written as isize
                };
            }
        };
        if iovec.len == 0 {
            continue;
        }
        // 首次写入之前校验整个 iovec。单块写入直接复用已固定的页。
        let Ok(buffer) = pin_user_readable(&mm, iovec.base as *const u8, iovec.len) else {
            return if total_written == 0 {
                EFAULT.as_isize()
            } else {
                total_written as isize
            };
        };
        // 大范围预检后立即释放，避免在阻塞写入时一直持有整段页帧。
        let mut single_chunk = (iovec.len <= WRITEV_CHUNK_MAX).then_some(buffer);
        let mut written_in_iov = 0usize;
        while written_in_iov < iovec.len {
            if nonblock && !file.ready_to_write() {
                return if total_written == 0 {
                    EAGAIN.as_isize()
                } else {
                    total_written as isize
                };
            }
            let chunk_len = (iovec.len - written_in_iov).min(WRITEV_CHUNK_MAX);
            let Some(chunk_base) = iovec.base.checked_add(written_in_iov) else {
                return if total_written == 0 {
                    EFAULT.as_isize()
                } else {
                    total_written as isize
                };
            };
            let user_buffer = if let Some(buffer) = single_chunk.take() {
                buffer
            } else {
                let Ok(buffer) = pin_user_readable(&mm, chunk_base as *const u8, chunk_len) else {
                    return if total_written == 0 {
                        EFAULT.as_isize()
                    } else {
                        total_written as isize
                    };
                };
                buffer
            };
            /*if fd == 2 {
                print!("[STDERR PID {}] ", proc.pid.0);
                for buf in user_buffer.segments() {
                    // 尝试将字节数组转为 UTF-8 字符串
                    if let Ok(s) = core::str::from_utf8(buf) {
                        print!("{}", s);
                    } else {
                        // 如果有无法解析的字符，打印提示
                        print!("<Non-UTF8-Data>");
                    }
                }
                println!(" "); // 换行，方便查看
            }*/
            let written = if nonblock {
                match file.write_nonblock(user_buffer) {
                    Ok(written) => written,
                    Err(err) => {
                        return if total_written == 0 {
                            err.as_isize()
                        } else {
                            total_written as isize
                        };
                    }
                }
            } else {
                file.write(user_buffer)
            };
            if written == 0 && chunk_len > 0 {
                if let Some(err) = file.check_write_error() {
                    return if total_written == 0 {
                        err.as_isize()
                    } else {
                        total_written as isize
                    };
                }
                warn!(
                    "pid[{}] [sys_writev] FATAL: Underlying file returned 0 on write! fd={}",
                    task.getpid(),
                    fd
                );
                return total_written as isize;
            }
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
