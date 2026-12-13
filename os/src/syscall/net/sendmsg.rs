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
    drop(inner);
    if !file.writable() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }
    let msg = crate::mm::translated_read(&mm, msg_ptr);
    let mut buffers = alloc::vec::Vec::new();
    for i in 0..msg.msg_iovlen {
        let iov_ptr = (msg.msg_iov + i * core::mem::size_of::<IoVec>()) as *const IoVec;
        let iov = crate::mm::translated_read(&mm, iov_ptr);

        if iov.iov_len > 0 {

            let mut iov_bufs = crate::mm::translated_byte_buffer(&mm, iov.iov_base as *const u8, iov.iov_len);
            buffers.append(&mut iov_bufs);
        }
    }


    let user_buf = crate::mm::UserBuffer::new(buffers);
    file.write(user_buf) as isize
}
