use super::*;

///  获取套接字选项参数
/// - fd: 套接字文件描述符
/// - level: 协议栈层级
/// - optname: 欲查询的选项名
/// - optval: 指向用户态缓冲区的指针，用于接收查询结果
/// - optlen: 指向用户态 u32 的指针，输入时表示 optval 的最大容量，输出时表示实际写入的长度
pub fn sys_getsockopt(
    fd: usize,
    level: i32,
    optname: i32,
    optval: *mut u8,
    optlen: *mut u32,
) -> isize {
    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }

    let _file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    const SOL_SOCKET: i32 = 1; // 通用套接字
    const SO_SNDBUF: i32 = 7; // 发送缓冲区大小
    const SO_RCVBUF: i32 = 8; // 接收缓冲区大小
    let Ok(len) = read_user(&mm, optlen) else {
        return EFAULT.as_isize();
    };
    let is_buffer_size = level == SOL_SOCKET && matches!(optname, SO_SNDBUF | SO_RCVBUF);
    if len < 4 {
        return if is_buffer_size { EINVAL.as_isize() } else { 0 };
    }
    let value: i32 = if is_buffer_size { 16384 } else { 0 };
    if write_user(&mm, optval.cast::<i32>(), value).is_err()
        || write_user(&mm, optlen, 4u32).is_err()
    {
        return EFAULT.as_isize();
    }
    0
}
