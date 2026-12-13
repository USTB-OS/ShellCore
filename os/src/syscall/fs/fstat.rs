use super::*;

pub fn sys_fstat(fd: usize, st: *mut Stat) -> isize {
    let mm = current_user_mm();
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }
    if let Some(file) = &inner.fds[fd].file {
        let file = file.clone();
        drop(inner);
        let mut stat = file.get_stat();
        if let Some(&(asec, ansec, msec, mnsec)) =
            crate::syscall::fs::TIME_CACHE.lock().get(&stat.ino)
        {
            stat.atime_sec = asec;
            stat.atime_nsec = ansec;
            stat.mtime_sec = msec;
            stat.mtime_nsec = mnsec;
        }
        if write_user(&mm, st, stat).is_err() {
            return EFAULT.as_isize();
        }
        0
    } else {
        return EBADF.as_isize();
    }
}
