use super::*;

/// 接收复杂消息 (Gather IO)
/// 系统调用号: 212
pub fn sys_recvmsg(fd: usize, msg_ptr: *mut MsgHdr, _flags: i32) -> isize {
    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    let fd_status = inner.fds[fd].status;
    drop(inner);

    if let Some(udp_socket) = file
        .as_any()
        .downcast_ref::<crate::net::socket::UdpSocket>()
    {
        let mut msg: MsgHdr = crate::mm::translated_read(&mm, msg_ptr);
        let mut iovecs = alloc::vec::Vec::new();
        let mut capacity = 0usize;
        for index in 0..msg.msg_iovlen.min(1024) {
            let iov_ptr =
                (msg.msg_iov + index * core::mem::size_of::<IoVec>()) as *const IoVec;
            let iov: IoVec = crate::mm::translated_read(&mm, iov_ptr);
            capacity = capacity.saturating_add(iov.iov_len).min(65_535);
            iovecs.push(iov);
        }

        let nonblocking = (_flags & 0x40) != 0 || (fd_status & 0o4000) != 0;
        let mut packet = vec![0u8; capacity];
        loop {
            net_poll();
            let Some((read_len, src_ep)) = udp_socket.recvfrom(&mut packet) else {
                if nonblocking {
                    return EAGAIN.as_isize();
                }
                if get_pending_signals().contains(crate::task::SignalFlags::SIGALRM) {
                    return EINTR.as_isize();
                }
                crate::task::suspend_current_and_run_next();
                continue;
            };

            let mut copied = 0usize;
            for iov in &iovecs {
                if copied == read_len {
                    break;
                }
                let mut user_bufs = crate::mm::translated_byte_buffer_mut(
                    &mm,
                    iov.iov_base as *mut u8,
                    iov.iov_len,
                );
                for user_buf in user_bufs.iter_mut() {
                    let copy_len = user_buf.len().min(read_len - copied);
                    user_buf[..copy_len]
                        .copy_from_slice(&packet[copied..copied + copy_len]);
                    copied += copy_len;
                    if copied == read_len {
                        break;
                    }
                }
            }

            if msg.msg_name != 0 {
                let mut sockaddr = [0u8; 16];
                sockaddr[0..2].copy_from_slice(&2u16.to_ne_bytes());
                sockaddr[2..4].copy_from_slice(&src_ep.port.to_be_bytes());
                let smoltcp::wire::IpAddress::Ipv4(ipv4) = src_ep.addr;
                sockaddr[4..8].copy_from_slice(&ipv4.0);
                let name_len = (msg.msg_namelen as usize).min(sockaddr.len());
                let mut name_bufs = crate::mm::translated_byte_buffer_mut(
                    &mm,
                    msg.msg_name as *mut u8,
                    name_len,
                );
                let mut name_copied = 0usize;
                for name_buf in name_bufs.iter_mut() {
                    let copy_len = name_buf.len().min(name_len - name_copied);
                    name_buf[..copy_len]
                        .copy_from_slice(&sockaddr[name_copied..name_copied + copy_len]);
                    name_copied += copy_len;
                }
                msg.msg_namelen = 16;
            } else {
                msg.msg_namelen = 0;
            }
            msg.msg_flags = 0;
            crate::mm::translated_write(&mm, msg_ptr, msg);
            return read_len as isize;
        }
    }

    if !file.readable() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }



    // 1. 读出 MsgHdr 控制结构
    let mut msg = crate::mm::translated_read(&mm, msg_ptr);

    // 2. 遍历提取用户的读缓冲 (IoVec)
    let mut buffers = alloc::vec::Vec::new();
    for i in 0..msg.msg_iovlen {
        let iov_ptr = (msg.msg_iov + i * core::mem::size_of::<IoVec>()) as *const IoVec;
        let iov = crate::mm::translated_read(&mm, iov_ptr);

        if iov.iov_len > 0 {

            let mut iov_bufs = crate::mm::translated_byte_buffer_mut(&mm, iov.iov_base as *mut u8, iov.iov_len);
            buffers.append(&mut iov_bufs);
        }
    }


    let user_buf = crate::mm::UserBuffer::new(buffers);
    let read_len = file.read(user_buf);

    if read_len > 0 && msg.msg_name != 0 && msg.msg_namelen >= 12 {
        // 构造合法的 sockaddr_nl
        if file.as_any().is::<StandardNetlinkSocket>(){
        let mut sa_nl = [0u8; 12];
        sa_nl[0..2].copy_from_slice(&16u16.to_ne_bytes()); // nl_family = AF_NETLINK
        sa_nl[4..8].copy_from_slice(&0u32.to_ne_bytes());  // nl_pid = 0

        // 安全地将 12 字节写入用户态提供的 msg_name 指针
        let mut name_bufs = crate::mm::translated_byte_buffer_mut(&mm, msg.msg_name as *mut u8, 12);
        let mut current = 0;
        for buf in name_bufs.iter_mut() {
            let copy_len = buf.len().min(12 - current);
            buf[..copy_len].copy_from_slice(&sa_nl[current..current + copy_len]);
            current += copy_len;
            if current == 12 { break; }
        }

        // 更新实际写回的名字长度
        msg.msg_namelen = 12;
        crate::mm::translated_write(&mm, msg_ptr, msg);
        }
    }

    // 如果读不到数据，返回 EAGAIN 让应用层重试
    if read_len == 0 {
        if (_flags & 0x40) != 0 { // MSG_DONTWAIT
            return EAGAIN.as_isize();
        } else {

            return 0;
        }
    }
    read_len as isize
}
