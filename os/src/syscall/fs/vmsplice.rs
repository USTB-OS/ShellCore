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
    let fd_status = fd_entry.status();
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
        let mut total_written = 0usize;

        for i in 0..iovcnt {
            let Some(iov_addr) = (iov as usize).checked_add(i * core::mem::size_of::<IoVec>())
            else {
                return partial_io(total_written, EFAULT);
            };
            let iovec: IoVec = match read_user(&mm, iov_addr as *const IoVec) {
                Ok(io) => io,
                Err(_) => {
                    return partial_io(total_written, EFAULT);
                }
            };
            if iovec.len == 0 {
                continue;
            }
            if iovec.len > IOV_BUF_MAX {
                return partial_io(total_written, EINVAL);
            }

            let Ok(user_buffer) = pin_user_readable(&mm, iovec.base as *const u8, iovec.len) else {
                return partial_io(total_written, EFAULT);
            };
            if user_buffer.len() == 0 {
                return partial_io(total_written, EFAULT);
            }

            // Always perform a one-shot nonblocking write to avoid self-deadlock
            // when producer and consumer progress happen in the same userspace loop.
            let written = match file.write(user_buffer, crate::fs::OpenFlags::NONBLOCK) {
                Ok(n) => n,
                Err(err) => return partial_io(total_written, err),
            };

            if written == 0 {
                break;
            }

            total_written += written;
            if written < iovec.len {
                break;
            }
        }
        total_written as isize
    } else {
        if let Ok(iov) = read_user(&mm, iov as *const IoVec) {
            let len = iov.len;
            let Ok(user_buffer) = crate::mm::pin_user_writable(&mm, iov.base as *mut u8, len)
            else {
                return EFAULT.as_isize();
            };
            file.read(
                user_buffer,
                (flags & SPLICE_F_NONBLOCK != 0) || (fd_status & (O_NONBLOCK | O_NDELAY) != 0),
            )
            .map_or_else(|err| err.as_isize(), |n| n as isize)
        } else {
            EFAULT.as_isize()
        }
    }
}
