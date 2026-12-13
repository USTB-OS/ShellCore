use super::*;

/// 发起网络连接。
/// 从用户态读取目标 sockaddr_in（IP和端口），转换成大端序网络地址，并调用底层 TcpSocket 尝试建立连接。
pub fn sys_connect(fd: usize, addr: *const u8, addrlen: u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();

    drop(inner);
    if addrlen < 16 {
        return Errno::EINVAL.as_isize();
    }
    if addr.is_null() {
        return Errno::EFAULT.as_isize();
    }
    let family_bytes = {
        if let Some(b) = try_translated_read(&mm, addr as *const [u8; 2]) {
            b
        } else {
            return EFAULT.as_isize();
        }
    };
    let sa_family = u16::from_ne_bytes(family_bytes);
    const AF_UNSPEC: u16 = 0;
    const AF_INET: u16 = 2;
    if sa_family == AF_UNSPEC {
        if let Some(tcp_socket) = file.as_any().downcast_ref::<TcpSocket>() {
            tcp_socket.disconnect();
        }
        if let Some(upd_socket) = file.as_any().downcast_ref::<UdpSocket>() {
            upd_socket.disconnect();
        }
        return 0;
    }
    if sa_family != AF_INET {
        return Errno::EAFNOSUPPORT.as_isize();
    }
    let sockaddr = {
        if let Some(s) = try_translated_read(&mm, addr as *const [u8; 16]) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    let port = u16::from_be_bytes([sockaddr[2], sockaddr[3]]);
    let ip = [sockaddr[4], sockaddr[5], sockaddr[6], sockaddr[7]];
    let endpoint = smoltcp::wire::IpEndpoint::new(
        smoltcp::wire::IpAddress::Ipv4(smoltcp::wire::Ipv4Address(ip)),
        port
    );
    if let Some(tcp_socket) = file.as_any().downcast_ref::<TcpSocket>() {
        let connect_res = tcp_socket.connect(endpoint);
        if connect_res < 0 {
            warn!(
                "[net/connect] pid={} fd={} remote={} start_failed={}",
                task.getpid(), fd, endpoint, connect_res
            );
            return connect_res;
        }
        warn!(
            "[net/connect] pid={} fd={} local={:?} remote={} state=SynSent",
            task.getpid(), fd, tcp_socket.local_endpoint(), endpoint
        );
        let interrupting_signals = crate::task::SignalFlags::SIGALRM
            | crate::task::SignalFlags::SIGTERM
            | crate::task::SignalFlags::SIGINT
            | crate::task::SignalFlags::SIGKILL;
        let mut previous_state = smoltcp::socket::tcp::State::SynSent;
        loop {
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let smol_socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(tcp_socket.handle);
            let state = smol_socket.state();
            drop(sockets);
            if state != previous_state {
                warn!(
                    "[net/connect] pid={} fd={} local={:?} remote={} {:?}->{:?}",
                    task.getpid(), fd, tcp_socket.local_endpoint(), endpoint,
                    previous_state, state
                );
                previous_state = state;
            }
            if state == smoltcp::socket::tcp::State::Established {
                break;
            }
            if state == smoltcp::socket::tcp::State::Closed {
                return Errno::ECONNREFUSED.as_isize();
            }
            net_poll();
            crate::timer::check_timers();
            if get_pending_signals().intersects(interrupting_signals) {
                return Errno::EINTR.as_isize();
            }
            crate::task::suspend_current_and_run_next();
        }

        0 // 握手成功，返回 0
    }
    else if let Some(udp_socket) = file.as_any().downcast_ref::<UdpSocket>() {
        udp_socket.connect(endpoint);
        0
    } else {
        Errno::ENOTSOCK.as_isize()
    }

}
