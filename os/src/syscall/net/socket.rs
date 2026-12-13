use super::*;

pub fn sys_socket(domain: usize, socket_type: usize, protocol: usize) -> isize {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let mut inner = files.exclusive_access();
    // 1. 提取标志位
    let cloexec = (socket_type & 0o2000000) != 0;
    let nonblock = (socket_type & 0o4000) != 0;
    // 2. 提取真正的 socket 核心类型 (屏蔽掉标志位)
    let real_socket_type = socket_type & 0xff;
    const AF_UNIX: usize = 1;
    const AF_INET: usize = 2;
    const AF_NETLINK: usize = 16;
    if domain != AF_INET && domain != AF_UNIX && domain != AF_NETLINK {
        return crate::syscall::errno::Errno::EAFNOSUPPORT.as_isize();
    }
    // 3. 寻找空闲 FD
    let fd = match inner.alloc_fd(task.nofile_limit()) {
        Some(fd) => fd,
        None => return Errno::EMFILE.as_isize(),
    };
    // 4. 根据类型分配不同的 Socket
    let socket_file: Arc<dyn crate::fs::File> = if domain == AF_NETLINK {
        // netlink
        Arc::new(crate::net::netlink::StandardNetlinkSocket::new(protocol as i32))
    } else if real_socket_type == 3 {
        // 如果是 RAW 套接字，分配 RawSocket，并传入协议号
        Arc::new(crate::net::socket::RawSocket::new(protocol as u8))
    } else if real_socket_type == 2 {
        // 如果是 UDP (SOCK_DGRAM)
        Arc::new(crate::net::socket::UdpSocket::new())
    } else {
        // 否则默认按 TCP (SOCK_STREAM) 处理
        Arc::new(crate::net::socket::TcpSocket::new())
    };
    let fd_desc = FileDescriptor {
        file: Some(socket_file),
        flags: FdFlags::from_bits_truncate(if nonblock { 0o4000 } else { 0 } | if cloexec { 0o2000000 } else { 0 }),
        status: if nonblock { 0o4000 } else { 0 },
    };
    inner.fds[fd] = fd_desc;
    warn!(
        "[kernel] sys_socket: pid={} created {} {} socket, protocol={}, nonblock={}, allocated fd={}",
        task.getpid(),                                // 当前进程 PID
        match domain {
            1 => "AF_UNIX",
            2 => "AF_INET",
            16 => "AF_NETLINK",
            _ => "UNKNOWN",
        },
        match real_socket_type { 3 => "RAW", 2 => "UDP", _ => "TCP" },// 核心类型字符串化
        protocol,                                 // 协议号
        nonblock,                                 // 是否是非阻塞
        fd                                        // 分配到的文件描述符
    );
    fd as isize
}
