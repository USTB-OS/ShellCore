use super::*;

/// 接收网络数据并获取来源地址。
/// 从 Socket 读取数据流，若用户提供了 src_addr 缓冲区，则额外将远程端点（remote_endpoint）的 IP 和端口信息写回用户空间。
pub fn sys_recvfrom(
    fd: usize,
    buf: *mut u8,
    len: usize,
    _flags: i32,
    src_addr: *mut u8,
    addrlen: *mut u32
) -> isize {
    const MSG_DONTWAIT: i32 = 0x40;
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    let fd_status = inner.fds[fd].status;
    drop(inner);
    let is_nonblocking = (_flags & MSG_DONTWAIT != 0)
        || (fd_status & 0o4000) != 0;
    if let Some(udp_socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        let mut data = vec![0u8; len];
        let timeout_opt = *udp_socket.recv_timeout.lock();
        let deadline_us = timeout_opt.map(|duration| {
            crate::arch::timer::get_time_us()
                .saturating_add(duration.as_micros().min(usize::MAX as u128) as usize)
        });
        loop {
            // smoltcp 依靠显式 poll 推动收发。必须先 poll、再检查接收队列和
            // 超时，否则 1us 之类的短超时会在回环包被分发前直接返回 EAGAIN。
            net_poll();
            if let Some((read_len, src_ep)) = udp_socket.recvfrom(&mut data) {
                // 把数据拷贝回用户的 buf
                if read_len > 0 {
                    let Some(mut user_buf) = crate::mm::translated_user_buffer_mut(&mm,
                        buf,
                        len,
                    ) else {
                        return Errno::EFAULT.as_isize();
                    };
                    let mut current = 0;
                    for buffer in user_buf.buffers.iter_mut() {
                        let copy_len = buffer.len().min(read_len - current);
                        buffer[..copy_len].copy_from_slice(&data[current..current + copy_len]);
                        current += copy_len;
                        if current == read_len { break; }
                    }
                }

                // 把发送方地址填回 src_addr
                if src_addr as usize != 0 && addrlen as usize != 0 {
                    let mut sockaddr_bytes = [0u8; 16];
                    sockaddr_bytes[0..2].copy_from_slice(&2u16.to_ne_bytes()); // AF_INET
                    sockaddr_bytes[2..4].copy_from_slice(&src_ep.port.to_be_bytes()); // 大端序端口
                    let smoltcp::wire::IpAddress::Ipv4(v4) = src_ep.addr;
                    sockaddr_bytes[4..8].copy_from_slice(&v4.0);

                    unsafe {
                        let mut user_len = {
                            if let Some(ul) = crate::mm::try_translated_read(&mm, addrlen) { ul }
                            else { return Errno::EFAULT.as_isize(); }
                        };
                        let copy_len = (user_len as usize).min(16);
                        let mut current_addr = src_addr as usize;
                        for i in 0..copy_len {
                            if !crate::mm::try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                                return Errno::EFAULT.as_isize();
                            }
                            current_addr += 1;
                        }
                        user_len = 16;
                        if !crate::mm::try_translated_write(&mm, addrlen, user_len) {
                            return Errno::EFAULT.as_isize();
                        }
                    }
                }
                return read_len as isize;
            } else {
                if is_nonblocking {
                    return Errno::EAGAIN.as_isize();
                }
                if let Some(deadline) = deadline_us {
                    if crate::arch::timer::get_time_us() >= deadline {
                        return crate::syscall::errno::Errno::EAGAIN.as_isize();
                    }
                }
                if get_pending_signals().contains(crate::task::SignalFlags::SIGALRM) {
                    return crate::syscall::errno::Errno::EINTR.as_isize();
                }
                crate::task::suspend_current_and_run_next();
                continue;
            }
        }
    }
    if let Some(raw_socket) = file.as_any().downcast_ref::<crate::net::socket::RawSocket>() {
        let mut data = vec![0u8; len];
        loop {
            net_poll();
            if let Some((read_len, source)) = raw_socket.try_recv_packet(&mut data) {
                let Some(mut user_buf) = crate::mm::translated_user_buffer_mut(&mm, buf, len) else {
                    return Errno::EFAULT.as_isize();
                };
                let mut copied = 0;
                for buffer in user_buf.buffers.iter_mut() {
                    let copy_len = buffer.len().min(read_len.saturating_sub(copied));
                    if copy_len == 0 {
                        break;
                    }
                    buffer[..copy_len].copy_from_slice(&data[copied..copied + copy_len]);
                    copied += copy_len;
                }
                if !src_addr.is_null() && !addrlen.is_null() {
                    let Some(user_len) = try_translated_read(&mm, addrlen) else {
                        return Errno::EFAULT.as_isize();
                    };
                    let mut sockaddr = [0u8; 16];
                    sockaddr[..2].copy_from_slice(&2u16.to_ne_bytes());
                    sockaddr[4..8].copy_from_slice(&source);
                    for (index, byte) in sockaddr[..(user_len as usize).min(16)].iter().enumerate() {
                        if !try_translated_write(&mm, (src_addr as usize + index) as *mut u8, *byte) {
                            return Errno::EFAULT.as_isize();
                        }
                    }
                    if !try_translated_write(&mm, addrlen, 16u32) {
                        return Errno::EFAULT.as_isize();
                    }
                }
                return read_len as isize;
            }
            if is_nonblocking {
                return Errno::EAGAIN.as_isize();
            }
            if !get_pending_signals().is_empty() {
                return Errno::EINTR.as_isize();
            }
            crate::task::suspend_current_and_run_next();
        }
    }

    let Some(user_buf) = crate::mm::translated_user_buffer_mut(&mm, buf, len) else {
        return Errno::EFAULT.as_isize();
    };
    let read_len = file.read(user_buf);
    if file.as_any().downcast_ref::<TcpSocket>().is_some() {
        warn!(
            "[net/recv] pid={} fd={} requested={} received={}",
            task.getpid(), fd, len, read_len as isize
        );
    }
    //用户提供了 src_addr 和 addrlen填入对端的 IP 和端口信息
    if src_addr as usize != 0 && addrlen as usize != 0 {
        if let Some(socket) = file.as_any().downcast_ref::<TcpSocket>() {
            if let Some(ep) = socket.remote_endpoint() {
                let mut sockaddr_bytes = [0u8; 16];
                sockaddr_bytes[0..2].copy_from_slice(&2u16.to_ne_bytes()); // 协议族 AF_INET
                sockaddr_bytes[2..4].copy_from_slice(&ep.port.to_be_bytes()); // 大端序端口
               let smoltcp::wire::IpAddress::Ipv4(v4) = ep.addr;
                    sockaddr_bytes[4..8].copy_from_slice(&v4.0); // IPv4
                unsafe {
                    let mut user_len = {
                        if let Some(ul) = try_translated_read(&mm, addrlen) {
                            ul
                        } else {
                            return EFAULT.as_isize();
                        }
                    };
                    let copy_len = (user_len as usize).min(16);
                    let mut current_addr = src_addr as usize;

                    for i in 0..copy_len {
                        if !try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]) {
                            return EFAULT.as_isize();
                        }
                        current_addr += 1;
                    }
                    user_len = 16;
                    if !try_translated_write(&mm, addrlen, user_len) {
                        return EFAULT.as_isize();
                    }
                }
            }
        }
    }

    read_len as isize
}
