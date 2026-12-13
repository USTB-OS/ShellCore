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

    let udp = file.as_any().downcast_ref::<UdpSocket>();
    if udp.is_none() && !file.readable() {
        return EBADF.as_isize();
    }
    let Ok(mut msg) = read_user(&mm, msg_ptr) else {
        return EFAULT.as_isize();
    };
    if let Some(udp_socket) = udp {
        let mut iovecs = alloc::vec::Vec::new();
        let mut capacity = 0usize;
        for index in 0..msg.msg_iovlen.min(1024) {
            let iov_ptr = (msg.msg_iov as *const IoVec).wrapping_add(index);
            let Ok(iov) = read_user(&mm, iov_ptr) else {
                return EFAULT.as_isize();
            };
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
                let len = iov.iov_len.min(read_len - copied);
                let Ok(mut dst) = crate::mm::pin_user_writable(&mm, iov.iov_base as *mut u8, len)
                else {
                    return EFAULT.as_isize();
                };
                dst.write(&packet[copied..copied + len]);
                copied += len;
            }

            if msg.msg_name != 0 {
                let mut sockaddr = [0u8; 16];
                sockaddr[0..2].copy_from_slice(&2u16.to_ne_bytes());
                sockaddr[2..4].copy_from_slice(&src_ep.port.to_be_bytes());
                let smoltcp::wire::IpAddress::Ipv4(ipv4) = src_ep.addr;
                sockaddr[4..8].copy_from_slice(&ipv4.0);
                let name_len = (msg.msg_namelen as usize).min(sockaddr.len());
                let Ok(mut dst) =
                    crate::mm::pin_user_writable(&mm, msg.msg_name as *mut u8, name_len)
                else {
                    return EFAULT.as_isize();
                };
                dst.write(&sockaddr[..name_len]);
                msg.msg_namelen = 16;
            } else {
                msg.msg_namelen = 0;
            }
            msg.msg_flags = 0;
            if write_user(&mm, msg_ptr, msg).is_err() {
                return EFAULT.as_isize();
            }
            return read_len as isize;
        }
    }

    let mut buffers = alloc::vec::Vec::new();
    for i in 0..msg.msg_iovlen {
        let iov_ptr = (msg.msg_iov as *const IoVec).wrapping_add(i);
        let Ok(iov) = read_user(&mm, iov_ptr) else {
            return EFAULT.as_isize();
        };
        if iov.iov_len == 0 {
            continue;
        }
        let Ok(pinned) = crate::mm::pin_user_writable(&mm, iov.iov_base as *mut u8, iov.iov_len)
        else {
            return EFAULT.as_isize();
        };
        buffers.extend(pinned.buffers);
    }
    let read_len = file.read(UserBuffer::new(buffers));
    if read_len > 0
        && msg.msg_name != 0
        && msg.msg_namelen >= 12
        && file.as_any().is::<StandardNetlinkSocket>()
    {
        let mut sa_nl = [0u8; 12];
        sa_nl[0..2].copy_from_slice(&16u16.to_ne_bytes()); // AF_NETLINK
        msg.msg_namelen = 12;
        if write_user(&mm, msg.msg_name as *mut [u8; 12], sa_nl).is_err()
            || write_user(&mm, msg_ptr, msg).is_err()
        {
            return EFAULT.as_isize();
        }
    }
    if read_len == 0 && (_flags & 0x40) != 0 {
        return EAGAIN.as_isize();
    }
    read_len as isize
}
