use super::*;

pub fn sys_getpeername(fd: usize, addr: *mut u8, addrlen: *mut u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();


    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    // 读取用户态传入的地址长度限制
    let mut user_len = unsafe {
        if let Some(ul) = try_translated_read(&mm, addrlen) {
            ul
        } else {
            return EFAULT.as_isize();
        }
    };
    let family: u16 = 2; // AF_INET
    let mut port: u16 = 0;
    let mut ip: [u8; 4] = [0, 0, 0, 0];
    // 向下转型为 TcpSocket
    if let Some(socket) = file.as_any().downcast_ref::<TcpSocket>() {
        // 通过 smoltcp 锁结构，拿到套接字状态
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let tcp_sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(socket.handle);
        // 只有在状态是已经建立连接、或是正在关闭（说明曾经连接过）时，才有对端信息
        if tcp_sock.is_active() || tcp_sock.state() != smoltcp::socket::tcp::State::Closed {
            // 获取远端（对端）的端点信息
            let remote_endpoint = tcp_sock.remote_endpoint();
            // 提取对端的端口号
            port = remote_endpoint.unwrap().port;
            // 提取对端的 IPv4 地址
         let smoltcp::wire::IpAddress::Ipv4(v4) = remote_endpoint.unwrap().addr ;

        } else {
            // Socket 没处于活跃连接状态，直接返回 ENOTCONN
            return crate::syscall::errno::Errno::ENOTCONN.as_isize();
        }
        // 统一组装 sockaddr_in 并写入用户态
        let mut sockaddr_bytes = [0u8; 16];
        sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
        sockaddr_bytes[2..4].copy_from_slice(&port.to_be_bytes());
        sockaddr_bytes[4..8].copy_from_slice(&ip);
        unsafe {
            let copy_len = (user_len as usize).min(16);
            let mut current_addr = addr as usize;
            for i in 0..copy_len {
                if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                    return EFAULT.as_isize();
                }
                current_addr += 1;
            }
            // 按照 POSIX 标准，必须回写实际的套接字地址长度（16 字节）
            if !try_translated_write(&mm, addrlen, 16u32) {
                return EFAULT.as_isize();
            }
        }
        return 0; // 成功
    } else if let Some(udp_sock) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        // 1. 先加锁，再解开 Option
        let ep_guard = udp_sock.remote_ep.lock();
        if let Some(endpoint) = *ep_guard {
            // 2. 提取端口和 IP
            let port = endpoint.port;
            let ip = match endpoint.addr {
                smoltcp::wire::IpAddress::Ipv4(v4) => v4.0, // 提取 IPv4 的 4 字节数组
                _ => [0u8; 4], // 暂时兼容其他情况
            };

            // 3. 统一组装 sockaddr_in (16字节)
            let mut sockaddr_bytes = [0u8; 16];
            let family: u16 = 2; // AF_INET = 2
            sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
            sockaddr_bytes[2..4].copy_from_slice(&port.to_be_bytes());
            sockaddr_bytes[4..8].copy_from_slice(&ip);

            // 4. 写回用户态空间 (仿照 TCP 分支的写法)
            unsafe {
                let copy_len = (user_len as usize).min(16);
                let mut current_addr = addr as usize;
                for i in 0..copy_len {
                    if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                        return crate::syscall::errno::Errno::EFAULT.as_isize();
                    }
                    current_addr += 1;
                }
                // 回写实际的套接字地址长度
                if !try_translated_write(&mm, addrlen, 16u32) {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
            }
            return 0; // 成功
        }else {
            return crate::syscall::errno::Errno::ENOTCONN.as_isize();
        }
    }
    else if  file.as_any().downcast_ref::<StandardNetlinkSocket>().is_some()
        || file.as_any().downcast_ref::<crate::net::socket::UnixSocket>().is_some()
    {
        return crate::syscall::errno::Errno::ENOTCONN.as_isize();
    }
    else {
        return ENOTSOCK.as_isize();
    }
}
