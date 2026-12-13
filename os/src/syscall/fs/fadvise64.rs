use super::*;

pub fn sys_fadvise64(fd: usize, _offset: usize, _len: usize, advice: i32) -> isize {
    const POSIX_FADV_NORMAL: i32 = 0;
    const POSIX_FADV_RANDOM: i32 = 1;
    const POSIX_FADV_SEQUENTIAL: i32 = 2;
    const POSIX_FADV_WILLNEED: i32 = 3;
    const POSIX_FADV_DONTNEED: i32 = 4;
    const POSIX_FADV_NOREUSE: i32 = 5;

    let file = {
        let files = current_files();
        let inner = files.exclusive_access();
        if fd >= inner.fds.len() {
            return EBADF.as_isize();
        }
        let Some(file) = inner.fds[fd].file.as_ref() else {
            return EBADF.as_isize();
        };
        file.clone()
    };

    if !matches!(
        advice,
        POSIX_FADV_NORMAL
            | POSIX_FADV_RANDOM
            | POSIX_FADV_SEQUENTIAL
            | POSIX_FADV_WILLNEED
            | POSIX_FADV_DONTNEED
            | POSIX_FADV_NOREUSE
    ) {
        return EINVAL.as_isize();
    }
    if file.as_any().is::<crate::fs::Pipe>() {
        return ESPIPE.as_isize();
    }

    // The advice is not acted upon yet; report that explicitly instead of
    // claiming that the kernel applied it.
    ENOSYS.as_isize()
}
