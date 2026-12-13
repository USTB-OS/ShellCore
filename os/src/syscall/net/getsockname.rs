use super::*;

/// 获取指定 Socket 的本地地址和端口信息。
/// 将内核中 Socket 的 local_endpoint 信息格式化为 sockaddr_in 结构并拷贝回用户空间。 asd
pub fn sys_getsockname(fd: usize, addr: *mut u8, addrlen: *mut u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize(); // EBADF
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);
    let mut user_len = unsafe {
        if let Some(ul) = try_translated_read(&mm, addrlen) {
            ul
        } else {
            return EFAULT.as_isize();
        }
    };
    let mut is_ip_socket = false;
    let family: u16 = 2; // AF_INET
    let mut port: u16 = 0;
    let mut ip: [u8; 4] = [0, 0, 0, 0];

    if let Some(socket) = file.as_any().downcast_ref::<TcpSocket>() {
        // 1. 处理 TCP Socket
       let port_lock = socket.local_port.lock();
        if let Some(p) = *port_lock {
            port = p;
        }
        else if let Some(ep) = socket.local_endpoint() {
            port = ep.port;
             let smoltcp::wire::IpAddress::Ipv4(v4) = ep.addr;
                ip = v4.0;
        }
        is_ip_socket = true;
    } else if let Some(socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        // 2. 处理 UDP Socket
        let port_lock = socket.local_port.lock();
        if let Some(p) = *port_lock {
            port = p;
        } else {
            let sockets = crate::net::SOCKET_SET.exclusive_access();
            let udp_sock = sockets.get::<smoltcp::socket::udp::Socket>(socket.handle);
            let ep = udp_sock.endpoint();
            port = ep.port;
            if let Some(smoltcp::wire::IpAddress::Ipv4(v4)) = ep.addr {
                ip = v4.0;
            }
        }
        drop(port_lock);
        is_ip_socket = true;
    }

    // 3. 如果是 TCP 或 UDP，统一组装 sockaddr_in 并写入用户态
    if is_ip_socket {
        let mut sockaddr_bytes = [0u8; 16];
        sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
        sockaddr_bytes[2..4].copy_from_slice(&port.to_be_bytes());
        sockaddr_bytes[4..8].copy_from_slice(&ip);

        unsafe {
            if let Some(user_len) = try_translated_read(&mm, addrlen) {
                let copy_len = (user_len as usize).min(16);
                let mut current_addr = addr as usize;
                for i in 0..copy_len {
                    if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                        return EFAULT.as_isize();
                    }
                    current_addr += 1;
                }
                if !try_translated_write(&mm, addrlen, 16u32) {
                    return EFAULT.as_isize();
                }
            } else {
                return EFAULT.as_isize();
            }
        }
        return 0; // 成功
    }
    else if let Some(_nl_socket) = file.as_any().downcast_ref::<StandardNetlinkSocket>() {
        // Netlink 的地址结构是 sockaddr_nl，标准长度为 12 字节
        let family: u16 = 16; // AF_NETLINK = 16
        let mut sockaddr_bytes = [0u8; 12];
        sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
        sockaddr_bytes[4..8].copy_from_slice(&0u32.to_ne_bytes());
        let copy_len = (user_len as usize).min(12);
        let mut current_addr = addr as usize;
        for i in 0..copy_len {
            unsafe {
                if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
            }
            current_addr += 1;
        }
        unsafe {
            if !try_translated_write(&mm, addrlen, 12u32) {
                return crate::syscall::errno::Errno::EFAULT.as_isize();
            }
        }
        return 0;
    }
    // 匹配 AF_UNIX 套接字
    else if let Some(_unix_socket) = file.as_any().downcast_ref::<crate::net::socket::UnixSocket>() {
        let family: u16 = 1;
        let mut sockaddr_bytes = [0u8; 110];
        sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
        let copy_len = (user_len as usize).min(110);
        let mut current_addr = addr as usize;
        for i in 0..copy_len {
            unsafe {
                if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
            }
            current_addr += 1;
        }

        unsafe {
            if !try_translated_write(&mm, addrlen, copy_len as u32) {
                return crate::syscall::errno::Errno::EFAULT.as_isize();
            }
        }
        return 0;
    }
    else {
        return ENOTSOCK.as_isize(); // ENOTSOCK (不是一个 Socket)
    }
}
