use super::*;

pub fn sys_write(fd: usize, buf: *const u8, len: usize) -> isize {
    let mm = current_user_mm();
    let task = current_task().unwrap();
    let files = current_files();
    let inner = files.exclusive_access();
    info!(
        "pid[{}] [sys_write] ENTER fd={}, buf={:#x}, len={}",
        task.getpid(),
        fd,
        buf as usize,
        len
    );
    // 检查 FD 是否越界或未打开
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize(); // 注意引入正确的 EBADF 路径
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();

    let status = inner.fds[fd].status();
    drop(inner);
    if !file.writable() {
        return EBADF.as_isize();
    }
    // write(2) copies bytes from user space into the kernel/file.  The user
    // buffer only needs to be readable; requiring write permission rejects
    // valid string literals and other read-only mappings with EFAULT.
    let Ok(user_buffer) = crate::mm::pin_user_readable(&mm, buf, len) else {
        return EFAULT.as_isize();
    };

    let flags = crate::fs::OpenFlags::from_bits_truncate(status as u32);
    file.write(user_buffer, flags)
        .map_or_else(|err| err.as_isize(), |n| n as isize)
}
