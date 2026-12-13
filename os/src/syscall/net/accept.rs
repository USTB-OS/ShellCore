use super::*;

pub fn sys_accept(fd: usize, addr: *mut u8, addrlen: *mut u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let (file, status) = {
            let inner = files.exclusive_access();
            const O_PATH: usize = 0o10000000;

            if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
                return crate::syscall::errno::Errno::EBADF.as_isize();
            }
            let status = inner.fds[fd].status;
            if (status & O_PATH) != 0 {
                return crate::syscall::errno::Errno::EBADF.as_isize();
            }
            (inner.fds[fd].file.as_ref().unwrap().clone(), status)
        };
    const O_NONBLOCK: usize = 0o4000;
    let fatal_signals = crate::task::SignalFlags::SIGKILL
                | crate::task::SignalFlags::SIGTERM
                | crate::task::SignalFlags::SIGINT
                | crate::task::SignalFlags::SIGALRM;
    if let Some(orig_socket) = file.as_any().downcast_ref::<TcpSocket>() {
        let mut local_port = 0;
        let mut remote_ep = None;
        let mut accepted_handle = orig_socket.handle;
        // 阻塞式 accept 没有隐含超时：除非连接到达、收到可递送信号，或 fd 为非阻塞，
        // 否则应持续等待。心跳只用于证明任务仍在被调度，不改变系统调用语义。
        let wait_started_ms = crate::timer::get_time_ms();
        let mut next_heartbeat_ms = wait_started_ms.saturating_add(ACCEPT_HEARTBEAT_INTERVAL_MS);
        if (status & O_NONBLOCK) == 0 {
            warn!(
                "[kernel] sys_accept: pid={} fd={} entering blocking wait",
                task.getpid(),
                fd
            );
        }
        loop {
            crate::net::net_poll();
            let mut is_established = false;
            let state;
            {
                let mut sockets = crate::net::SOCKET_SET.exclusive_access();
                let mut handles = alloc::vec![orig_socket.handle];
                handles.extend(orig_socket.backlog_handles.lock().iter().copied());
                let mut observed_state = State::Listen;
                for handle in handles {
                    let smol_socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                    observed_state = smol_socket.state();
                    if matches!(observed_state, State::Established | State::SynReceived | State::CloseWait) {
                        is_established = true;
                        accepted_handle = handle;
                        if let Some(ep) = smol_socket.local_endpoint() {
                            local_port = ep.port;
                        }
                        remote_ep = smol_socket.remote_endpoint();
                        break;
                    }
                }
                state = observed_state;
            }
            if is_established {
                warn!(
                    "[kernel] sys_accept: pid={} fd={} connection ready after {} ms, state={:?}",
                    task.getpid(),
                    fd,
                    crate::timer::get_time_ms().saturating_sub(wait_started_ms),
                    state
                );
                break;
            }
            let current_time_ms = crate::timer::get_time_ms();
            if current_time_ms >= next_heartbeat_ms {
                warn!(
                    "[kernel] sys_accept: pid={} fd={} still waiting for a connection ({} ms), state={:?}",
                    task.getpid(),
                    fd,
                    current_time_ms.saturating_sub(wait_started_ms),
                    state
                );
                next_heartbeat_ms = current_time_ms.saturating_add(ACCEPT_HEARTBEAT_INTERVAL_MS);
            }
            if (status & O_NONBLOCK) != 0 {
                return crate::syscall::errno::Errno::EAGAIN.as_isize();
            }
            crate::task::suspend_current_and_run_next();
            if get_pending_signals().intersects(fatal_signals) {
                return Errno::EINTR.as_isize();
            }
        }
        let mut inner = files.exclusive_access();
        let new_fd = match inner.alloc_fd(task.nofile_limit()) {
            Some(idx) => idx,
            None => return crate::syscall::errno::Errno::EMFILE.as_isize(),
        };
        let accepted_file: Arc<dyn crate::fs::File>;
        if accepted_handle == orig_socket.handle {
            let new_listener = Arc::new(TcpSocket::new());
            {
                let mut old_backlog = orig_socket.backlog_handles.lock();
                let mut new_backlog = new_listener.backlog_handles.lock();
                core::mem::swap(&mut *old_backlog, &mut *new_backlog);
            }
            if local_port != 0 {
                let mut sockets = crate::net::SOCKET_SET.exclusive_access();
                let _ = sockets
                    .get_mut::<smoltcp::socket::tcp::Socket>(new_listener.handle)
                    .listen(local_port);
            }
            new_listener.is_listener.store(true, Ordering::SeqCst);
            *new_listener.local_port.lock() = Some(local_port);
            orig_socket.is_listener.store(false, Ordering::SeqCst);
            inner.fds[fd].file = Some(new_listener);
            accepted_file = file.clone();
        } else {
            orig_socket.backlog_handles.lock().retain(|&h| h != accepted_handle);
            accepted_file = Arc::new(TcpSocket::from_accepted_handle(accepted_handle));
            if local_port != 0 {
                let _ = orig_socket.add_backlog_listener(local_port);
            }
        }
        inner.fds[new_fd] = FileDescriptor {
            file: Some(accepted_file),
            flags: FdFlags::empty(),
            status:O_RDWR as usize ,
        };
        drop(inner);
        // 把客户端的 IP 和端口写回给 addr 指针
        if addr as usize != 0 && addrlen as usize != 0 {
            if let Some(ep) = remote_ep {
                let family: u16 = 2; // AF_INET
                let port = ep.port;
                let mut ip = [0u8; 4];
                let smoltcp::wire::IpAddress::Ipv4(v4) = ep.addr;
                ip = v4.0;
                let mut sockaddr_bytes = [0u8; 16];
                sockaddr_bytes[0..2].copy_from_slice(&family.to_ne_bytes());
                sockaddr_bytes[2..4].copy_from_slice(&port.to_be_bytes());
                sockaddr_bytes[4..8].copy_from_slice(&ip);

                unsafe {
                    if let Some(user_len) = crate::mm::try_translated_read(&mm, addrlen) {
                        let copy_len = (user_len as usize).min(16);
                        let mut current_addr = addr as usize;
                        for i in 0..copy_len {
                            let _ = crate::mm::try_translated_write(&mm, current_addr as *mut u8, sockaddr_bytes[i]);
                            current_addr += 1;
                        }
                        let _ = crate::mm::try_translated_write(&mm, addrlen, 16u32);
                    }
                }
            }
        }
        return new_fd as isize;
    } else {
        return crate::syscall::errno::Errno::ENOTSOCK.as_isize();
    }
}
