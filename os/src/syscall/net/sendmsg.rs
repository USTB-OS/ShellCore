use super::*;

/// 发送复杂消息 (Scatter IO)
/// 系统调用号: 211
pub fn sys_sendmsg(fd: usize, msg_ptr: *const MsgHdr, _flags: i32) -> isize {
    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    let mut write_flags = crate::fs::OpenFlags::from_bits_truncate(inner.fds[fd].status() as u32);
    if _flags & 0x40 != 0 {
        write_flags.insert(crate::fs::OpenFlags::NONBLOCK);
    }
    drop(inner);
    if !file.writable() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }
    let Ok(msg) = read_user(&mm, msg_ptr) else {
        return EFAULT.as_isize();
    };
    let mut buffers = UserBuffer::default();
    for i in 0..msg.msg_iovlen {
        let iov_ptr = (msg.msg_iov as *const IoVec).wrapping_add(i);
        let Ok(iov) = read_user(&mm, iov_ptr) else {
            return EFAULT.as_isize();
        };
        if iov.iov_len == 0 {
            continue;
        }
        let Ok(pinned) = crate::mm::pin_user_readable(&mm, iov.iov_base as *const u8, iov.iov_len)
        else {
            return EFAULT.as_isize();
        };
        buffers.append(pinned);
    }
    file.write(buffers, write_flags).map_or_else(|err| err.as_isize(), |n| n as isize)
}
