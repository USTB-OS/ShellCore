use super::*;

pub fn sys_vmsplice(fd: usize, iov: *const IoVec, iovcnt: usize, flags: u32) -> isize {
    //warn!("fd={}, iov={:?}, iovcnt={}, flags=0x{:x}", fd, iov, iovcnt, flags);
    const IOV_MAX: usize = 1024;
    const IOV_BUF_MAX: usize = 1024 * 1024; // 1 MiB per iovec element
    const SPLICE_F_MOVE: u32 = 0x01;
    const SPLICE_F_NONBLOCK: u32 = 0x02;
    const SPLICE_F_MORE: u32 = 0x04;
    const SPLICE_F_GIFT: u32 = 0x08;
    const SPLICE_FLAGS_MASK: u32 =
        SPLICE_F_MOVE | SPLICE_F_NONBLOCK | SPLICE_F_MORE | SPLICE_F_GIFT;

    if (flags & !SPLICE_FLAGS_MASK) != 0 {
        return EINVAL.as_isize();
    }
    if iovcnt > IOV_MAX {
        return EINVAL.as_isize();
    }
    if iovcnt > 0 && iov.is_null() {
        return EFAULT.as_isize();
    }

    let Some(task) = current_task() else {
        return ENOSYS.as_isize();
    };
    let mm = current_user_mm();

    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        warn!("vmsplice target fd {} out of range", fd);
        return EBADF.as_isize();
    }

    let fd_entry = &inner.fds[fd];
    let file = match fd_entry.file.as_ref() {
        Some(f) => f.clone(),
        None => {
            warn!("vmsplice target fd {} has no associated file", fd);
            return EBADF.as_isize();
        }
    };
    let fd_status = fd_entry.status;
    drop(inner);

    // vmsplice(..., fd, ...) writes user iov into a pipe.
    if !file.writable() && !file.readable() {
        warn!("vmsplice target fd {} is not writable", fd);
        return EBADF.as_isize();
    }
    if (file.get_stat().mode & S_IFMT) != crate::fs::S_IFIFO {
        warn!("vmsplice target fd {} is not a pipe", fd);
        return EBADF.as_isize();
    }
    if file.writable() {
        let nonblock =
            (flags & SPLICE_F_NONBLOCK) != 0 || (fd_status & (O_NONBLOCK | O_NDELAY)) != 0;
        let mut total_written = 0usize;

        for i in 0..iovcnt {
            let iov_addr = iov as usize + i * core::mem::size_of::<IoVec>();
            let iovec: IoVec = match try_translated_read(&mm, iov_addr as *const IoVec) {
                Some(io) => io,
                None => {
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
            if iovec.len > IOV_BUF_MAX {
                return if total_written == 0 {
                    EINVAL.as_isize()
                } else {
                    total_written as isize
                };
            }

            if !prepare_user_read(&mm, iovec.base, iovec.len) {
                return if total_written == 0 {
                    EFAULT.as_isize()
                } else {
                    total_written as isize
                };
            }

            if nonblock && !file.ready_to_write() {
                return if total_written == 0 {
                    EAGAIN.as_isize()
                } else {
                    total_written as isize
                };
            }
            let Some(user_buffer) = translated_user_buffer(&mm, iovec.base as *const u8, iovec.len)
            else {
                return if total_written == 0 {
                    EFAULT.as_isize()
                } else {
                    total_written as isize
                };
            };
            if user_buffer.len() == 0 {
                return if total_written == 0 {
                    EFAULT.as_isize()
                } else {
                    total_written as isize
                };
            }

            // Always perform a one-shot nonblocking write to avoid self-deadlock
            // when producer and consumer progress happen in the same userspace loop.
            let written = match file.write_nonblock(user_buffer) {
                Ok(n) => n,
                Err(err) => {
                    if !nonblock && err.as_isize() == EAGAIN.as_isize() {
                        break;
                    }
                    return if total_written == 0 {
                        err.as_isize()
                    } else {
                        total_written as isize
                    };
                }
            };

            if written == 0 {
                if let Some(err) = file.check_write_error() {
                    return if total_written == 0 {
                        err.as_isize()
                    } else {
                        total_written as isize
                    };
                }
                break;
            }

            total_written += written;
            if written < iovec.len {
                break;
            }
        }
        total_written as isize
    } else {
        if let Some(iov) = try_translated_read(&mm, iov as *const IoVec) {
            let len = iov.len;
            let Some(user_buffer) =
                crate::mm::translated_user_buffer_mut(&mm, iov.base as *mut u8, len)
            else {
                return EFAULT.as_isize();
            };
            file.read(user_buffer) as isize
        } else {
            EFAULT.as_isize()
        }
    }
}
