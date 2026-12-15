use super::*;

/// 发送数据到指定地址。
/// 对于 TCP 连接，目标地址通常被忽略。该函数将用户缓冲区数据通过文件系统的 write 接口发送至网络。
pub fn sys_sendto(
    fd: usize,
    buf: *const u8,
    len: usize,
    _flags: i32,
    dest_addr: *const u8,
    _addrlen: u32
) -> isize {

    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    let mut write_flags = crate::fs::OpenFlags::from_bits_truncate(inner.fds[fd].status() as u32);
    if _flags & 0x40 != 0 {
        write_flags.insert(crate::fs::OpenFlags::NONBLOCK);
    }
    drop(inner);
    if let Some(udp_socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        // Linux/POSIX 允许未显式 bind 的 UDP socket 直接 sendto。此时内核需要
        // 隐式分配一个本地临时端口，否则 smoltcp 会以 Unaddressable 拒绝发送。
        if udp_socket.local_port.lock().is_none() {
            let bind_ret = udp_socket.bind(alloc_ephemeral_port());
            if bind_ret < 0 {
                return bind_ret;
            }
        }
        // 1. 从用户空间拷贝出发送数据
        let mut data = vec![0u8; len];
        let Ok(user_buf) = crate::mm::pin_user_readable(&mm, buf, len) else {
            return Errno::EFAULT.as_isize();
        };
        let mut current = 0;
        for buffer in user_buf.segments() {
            let copy_len = buffer.len();
            data[current..current + copy_len].copy_from_slice(buffer);
            current += copy_len;
        }
        let remote_ep = if dest_addr as usize != 0 {
            let sockaddr_bytes = {
                if let Ok(s) = read_user(&mm, dest_addr as *const [u8; 16]) {
                    s
                } else {
                    return EFAULT.as_isize();
                }
            };
            let port = u16::from_be_bytes([sockaddr_bytes[2], sockaddr_bytes[3]]);
            let ip = smoltcp::wire::IpAddress::v4(
                sockaddr_bytes[4], sockaddr_bytes[5], sockaddr_bytes[6], sockaddr_bytes[7]
            );
            smoltcp::wire::IpEndpoint::new(ip, port)
        } else {
            // sendto(fd, ..., NULL, 0) on a connected datagram socket sends
            // to the peer selected by connect(2). c-ares uses exactly this
            // form for DNS queries.
            let Some(remote_ep) = *udp_socket.remote_ep.lock() else {
                return Errno::EDESTADDRREQ.as_isize();
            };
            remote_ep
        };
        loop {
            let ret = udp_socket.sendto(&data, remote_ep);
            // 如果底层的 smoltcp 缓冲区满了，
            if ret == EAGAIN.as_isize() {
                // 驱动网卡收发，把缓冲区里的包发出去
                net_poll();
                // 挂起当前任务，切换到其他任务
                suspend_current_and_run_next();
                continue;
            }
            if ret >= 0 {
                // send_slice 只把数据放入 smoltcp 的发送队列；立即轮询一次，
                // 让回环数据在随后 recvfrom 前进入接收 socket。
                net_poll();
            }
            return ret;
        }
    }

    if let Some(raw_socket) = file.as_any().downcast_ref::<crate::net::socket::RawSocket>() {
        let Ok(user_buf) = crate::mm::pin_user_readable(&mm, buf, len) else {
            return Errno::EFAULT.as_isize();
        };
        let mut data = vec![0u8; len];
        let mut copied = 0;
        for buffer in user_buf.segments() {
            data[copied..copied + buffer.len()].copy_from_slice(buffer);
            copied += buffer.len();
        }

        if !(data.len() >= 20 && data[0] >> 4 == 4) {
            if dest_addr.is_null() {
                return Errno::EDESTADDRREQ.as_isize();
            }
            let Ok(sockaddr) = read_user(&mm, dest_addr as *const [u8; 16]) else {
                return Errno::EFAULT.as_isize();
            };
            if u16::from_ne_bytes([sockaddr[0], sockaddr[1]]) != 2 {
                return Errno::EAFNOSUPPORT.as_isize();
            }
            let destination = [sockaddr[4], sockaddr[5], sockaddr[6], sockaddr[7]];
            let Some(packet) = wrap_raw_payload_in_ipv4(&data, raw_socket.protocol, destination) else {
                return Errno::EMSGSIZE.as_isize();
            };
            data = packet;
        }

        if raw_socket.send_packet(data) == 0 {
            return Errno::EAGAIN.as_isize();
        }
        net_poll();
        return len as isize;
    }
    loop {
        let Ok(user_buf) = crate::mm::pin_user_readable(&mm, buf, len) else {
            return Errno::EFAULT.as_isize();
        };
        let ret = match file.write(user_buf, write_flags) {
            Err(Errno::EAGAIN) if !write_flags.contains(crate::fs::OpenFlags::NONBLOCK) => {
                net_poll();
                suspend_current_and_run_next();
                continue;
            }
            Err(err) => return err.as_isize(),
            Ok(n) => n as isize,
        };
        net_poll();
        if file.as_any().downcast_ref::<TcpSocket>().is_some() {
            warn!("[net/send] pid={} fd={} requested={} sent={}", task.getpid(), fd, len, ret);
        }
        return ret;
    }
}
