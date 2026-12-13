use super::*;

/// 设置 socket 选项。
///
/// 参数含义：
/// - `fd`：目标 socket 的文件描述符。
/// - `level`：选项层级。当前识别 `SOL_SOCKET`。
/// - `optname`：具体选项名。当前支持 `SO_ATTACH_BPF`。
/// - `optval`：指向用户空间选项值缓冲区的指针。
/// - `optlen`：`optval` 缓冲区长度，单位为字节。
///
/// - 若 `fd` 无效，返回 `EBADF`。
/// - 若 `level == SOL_SOCKET && optname == SO_ATTACH_BPF`，则从 `optval` 中读取一个
///   `prog_fd`，并将其附着到 `UnixSocket`；要求 `optlen >= sizeof(i32)`。
/// - 对 UDP/TCP socket 的其他选项，当前为了兼容用户态探测逻辑，直接返回成功 `0`。
/// - 对非 socket 文件对象，返回 `ENOTSOCK`。
///

pub fn sys_setsockopt(
    fd: usize,
    level: usize,
    optname: usize,
    optval: *const u8,
    optlen: u32,
) -> isize {
    const SOL_SOCKET: usize = 1;
    const SO_ATTACH_BPF: usize = 50;
    const SO_RCVTIMEO: usize = 20; // 接收超时常量
    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    // 1. 检查 fd 是否合法
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }

    // 2. 获取文件对象
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner); // 提前释放进程锁
    if level == SOL_SOCKET && optname == SO_RCVTIMEO {
        if optlen < core::mem::size_of::<TimeVal>() as u32 || optval.is_null() {
            return Errno::EINVAL.as_isize();
        }
        // 从用户态读取 timeval 结构体
        let timeval = if let Some(tv) = try_translated_read(&mm, optval as *const TimeVal) {
            tv
        } else {
            return Errno::EFAULT.as_isize();
        };

        let timeout = if timeval.sec == 0 && timeval.usec == 0 {
            None
        } else {
            Some(core::time::Duration::from_secs(timeval.sec as u64)
                 + core::time::Duration::from_micros(timeval.usec as u64))
        };

        if let Some(udp_socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
            *udp_socket.recv_timeout.lock() = timeout;
            return 0;
        }
        if let Some(tcp_socket) = file.as_any().downcast_ref::<crate::net::socket::TcpSocket>() {
            // *tcp_socket.recv_timeout.lock() = timeout;
            return 0;
        }
    }
    if level == SOL_SOCKET && optname == SO_ATTACH_BPF {
        if optlen < core::mem::size_of::<i32>() as u32 || optval.is_null() {
            return Errno::EINVAL.as_isize();
        }
        let prog_fd = if let Some(fd) = try_translated_read(&mm, optval as *const i32) {
            fd
        } else {
            return Errno::EFAULT.as_isize();
        };
        if prog_fd < 0 || !crate::syscall::bpf::is_socket_filter_prog_fd(prog_fd as usize) {
            return Errno::EBADF.as_isize();
        }
        if let Some(socket) = file.as_any().downcast_ref::<UnixSocket>() {
            socket.attach_bpf(prog_fd as usize);
            return 0;
        }
    }
    if let Some(_udp_socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        return 0;
    }
    if file.as_any().downcast_ref::<crate::net::socket::RawSocket>().is_some() {
        return 0;
    }
    // 3. 检查这个文件到底是不是 Socket？
    if let Some(_socket) = file.as_any().downcast_ref::<crate::net::socket::TcpSocket>() {
        info!(
            "[setsockopt] fd: {}, level: {}, optname: {} (e.g. 20=SO_RCVTIMEO) -> Fake Success",
            fd, level, optname
        );
        return 0; // 成功！
    } else {
        return crate::syscall::errno::Errno::ENOTSOCK.as_isize();
    }
}
