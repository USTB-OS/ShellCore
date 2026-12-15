use super::*;

pub fn sys_lseek(fd: usize, offset: isize, whence: i32) -> isize {
    // warn!("[DEBUG VFS] sys_lseek: fd={}, offset={}, whence={}", fd, offset, whence);
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }

    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);
    file.lseek(offset, whence)
        .map_or_else(|err| err.as_isize(), |pos| pos as isize)
}
