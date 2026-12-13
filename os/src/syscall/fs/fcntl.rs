use super::*;

pub fn sys_fcntl(fd: usize, cmd: usize, arg: usize) -> isize {
    //warn!("sys_fcntl fd={}, cmd={}, arg={:#x}", fd, cmd, arg);
    let files = current_files();
    let mut inner = files.exclusive_access();

    let fd_valid = fd < inner.fds.len() && inner.fds[fd].file.is_some();
    if !fd_valid && cmd != F_DUPFD && cmd != F_DUPFD_CLOEXEC {
        return EBADF.as_isize();
    }

    if matches!(cmd, F_GETLK | F_SETLK | F_SETLKW) {
        let file = inner.fds[fd].file.as_ref().unwrap().clone();
        drop(inner);
        return posix_file_lock(&file, cmd, arg);
    }

    match cmd {
        F_DUPFD | F_DUPFD_CLOEXEC => {
            if !fd_valid {
                return EBADF.as_isize();
            }
            // 防溢出
            let nofile_limit =
                current_nofile_limit().min(crate::process::FileDescriptorTable::DEFAULT_LIMIT);
            if arg >= nofile_limit {
                return EBADF.as_isize();
            }
            let mut new_fd = arg;
            while new_fd < inner.fds.len() {
                if inner.fds[new_fd].file.is_none() {
                    break;
                }
                new_fd += 1;
            }
            // 再次检查
            if new_fd >= nofile_limit {
                return EBADF.as_isize();
            }
            if !ensure_fd_slots(&mut inner, new_fd + 1) {
                return EBADF.as_isize();
            }
            let file = Arc::clone(inner.fds[fd].file.as_ref().unwrap());
            let old_status = inner.fds[fd].status;
            inner.set_fd(
                new_fd,
                file,
                if cmd == F_DUPFD_CLOEXEC {
                    FdFlags::CLOEXEC
                } else {
                    FdFlags::empty()
                },
                old_status,
            );
            new_fd as isize
        }
        F_GETFD => {
            if inner.fds[fd].flags.contains(FdFlags::CLOEXEC) {
                FD_CLOEXEC as isize
            } else {
                0
            }
        }
        F_SETFD => {
            if (arg & FD_CLOEXEC) != 0 {
                inner.fds[fd].flags.insert(FdFlags::CLOEXEC);
            } else {
                inner.fds[fd].flags.remove(FdFlags::CLOEXEC);
            }
            0
        }
        F_GETFL => inner.fds[fd].status as isize,
        F_SETFL => {
            let old = inner.fds[fd].status;
            inner.fds[fd].status = (old & O_ACCMODE) | (arg & !O_ACCMODE);
            0
        }
        F_GETPIPE_SIZE => {
            if inner.fds[fd].file.as_ref().unwrap().get_stat().mode & S_IFMT != crate::fs::S_IFIFO {
                return EBADF.as_isize();
            }
            16 * 4096 as isize
        }
        _ => EINVAL.as_isize(),
    }
}
