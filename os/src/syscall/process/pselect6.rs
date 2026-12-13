use super::*;

pub fn sys_pselect6(
    nfds: usize,
    readfds_ptr: *mut usize,
    writefds_ptr: *mut usize,
    exceptfds_ptr: *mut usize,
    _timeout: *const usize,
    sigmask_arg: *const usize,
) -> isize {
    let nfds = nfds.min(64);
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let mm = current_user_mm();

    let _signal_mask_guard = if sigmask_arg as usize != 0 {
        let Some(mask_ptr) = try_translated_read(&mm, sigmask_arg) else {
            return EFAULT.as_isize();
        };
        let Some(sigsetsize) = try_translated_read(&mm, unsafe { sigmask_arg.add(1) }) else {
            return EFAULT.as_isize();
        };
        match install_temporary_signal_mask(mask_ptr, sigsetsize) {
            Ok(guard) => guard,
            Err(errno) => return errno,
        }
    } else {
        None
    };

    // 从用户空间读取 readfds 位图
    let mut readfds = 0usize;
    if readfds_ptr as usize != 0 {
        readfds = {
            if let Some(rf) = crate::mm::try_translated_read(&mm, readfds_ptr) {
                rf
            } else {
                return crate::syscall::errno::Errno::EFAULT.as_isize();
            }
        };
    }
    let mut writefds = 0usize;
    if writefds_ptr as usize != 0 {
        writefds = {
            if let Some(wf) = crate::mm::try_translated_read(&mm, writefds_ptr) {
                wf
            } else {
                return crate::syscall::errno::Errno::EFAULT.as_isize();
            }
        };
    }
    let mut exceptfds = 0usize;
    if exceptfds_ptr as usize != 0 {
        exceptfds = {
            if let Some(ef) = crate::mm::try_translated_read(&mm, exceptfds_ptr) {
                ef
            } else {
                return crate::syscall::errno::Errno::EFAULT.as_isize();
            }
        };
    }
    let has_timeout = _timeout as usize != 0;
    let mut deadline_ms: usize = 0;
    let mut timeout_ms: usize = 0;
    if has_timeout {
        let timespec = {
            if let Some(ts) = try_translated_read(&mm, _timeout as *const TimeSpec) {
                ts
            } else {
                return EFAULT.as_isize();
            }
        };
        // nsec 范围检查
        if timespec.tv_nsec >= 1_000_000_000 {
            return EINVAL.as_isize();
        }
        // 防溢出&非法值
        const MAX_TIMEOUT_SEC: usize = 86400;
        let sec = if timespec.tv_sec > MAX_TIMEOUT_SEC {
            return EINVAL.as_isize();
        } else {
            timespec.tv_sec
        };
        // 1. 计算原始的毫秒数
        let mut calculated_ms = sec
            .saturating_mul(1000)
            .saturating_add(timespec.tv_nsec / 1_000_000);

        // 2. 限制最大超时时间为两分钟 (120,000 毫秒)
        const TWO_MINUTES_MS: usize = 30_000;
        if calculated_ms > TWO_MINUTES_MS {
            calculated_ms = TWO_MINUTES_MS;
        }

        timeout_ms = calculated_ms;
        deadline_ms = crate::timer::get_time_ms().saturating_add(timeout_ms);
    }
    loop {
        if readfds_ptr as usize != 0 {
            readfds = {
                if let Some(rf) = crate::mm::try_translated_read(&mm, readfds_ptr) {
                    rf
                } else {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
            };
        }
        {
            let task_inner = task.inner_exclusive_access();
            let fatal_signals = crate::task::SignalFlags::SIGKILL
                | crate::task::SignalFlags::SIGTERM
                | crate::task::SignalFlags::SIGINT
                | crate::task::SignalFlags::SIGALRM;

            if task_inner.pending.flags().intersects(fatal_signals) {
                return crate::syscall::errno::Errno::EINTR.as_isize();
            }
        }
        let limit = {
            let files = files.exclusive_access();
            nfds.min(files.fds.len())
        };
        // 把当前进程塞进所有监听的等待队列
        {
            let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
            let process_inner = files.exclusive_access();
            for fd in 0..limit {
                let in_read = (readfds & (1usize << fd)) != 0;
                let in_write = (writefds & (1usize << fd)) != 0;
                if in_read || in_write {
                    if let Some(fd_file) = &process_inner.fds[fd].file {
                        if let Some(tcp_sock) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::TcpSocket>()
                        {
                            let mut handles = alloc::vec![tcp_sock.handle];
                            if tcp_sock.is_listener.load(Ordering::SeqCst) {
                                handles.extend(tcp_sock.backlog_handles.lock().iter().copied());
                            }
                            for handle in handles {
                                if let Some(socket_wait) = queues.get(&handle) {
                                    if in_read {
                                        socket_wait
                                            .rx_queue
                                            .exclusive_access()
                                            .push_back(task.clone());
                                    }
                                    if in_write {
                                        socket_wait
                                            .tx_queue
                                            .exclusive_access()
                                            .push_back(task.clone());
                                    }
                                }
                            }
                        } else if let Some(udp_sock) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::UdpSocket>()
                        {
                            if let Some(socket_wait) = queues.get(&udp_sock.handle) {
                                if in_read {
                                    socket_wait
                                        .rx_queue
                                        .exclusive_access()
                                        .push_back(task.clone());
                                }
                                if in_write {
                                    socket_wait
                                        .tx_queue
                                        .exclusive_access()
                                        .push_back(task.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        // 2检查所有的 FD 是否有数据就绪
        crate::net::net_poll();
        let mut ready_count = 0;
        let mut ready_readfds = 0usize;
        let mut ready_writefds = 0usize;
        let mut ready_exceptfds = 0usize;
        {
            /*let sockets = crate::net::SOCKET_SET.exclusive_access();
            for (handle, socket) in sockets.iter() {
                    println!("--- In SOCKET_SET: handle={:?} ---", handle);
                    match socket {
                        smoltcp::socket::Socket::Tcp(tcp_socket) => {
                            let state = tcp_socket.state(); // 获取 TCP 状态 (如 Listen, SynSent, Established 等)
                            let local_endpoint = tcp_socket.local_endpoint();
                            let remote_endpoint = tcp_socket.remote_endpoint();
                            println!("  [TCP] State: {:?}", state);
                            println!("  Local:  {:?}", local_endpoint);
                            println!("  Remote: {:?}", remote_endpoint);
                            println!("  Can send: {}, Can recv: {}", tcp_socket.can_send(), tcp_socket.can_recv());
                        },
                        smoltcp::socket::Socket::Udp(udp_socket) => {
                            println!("  [UDP] Local: {:?}", udp_socket.endpoint());
                            println!("  Can send: {}, Can recv: {}", udp_socket.can_send(), udp_socket.can_recv());
                        },
                        // 其他可能存在的 socket 类型（例如 Raw, Icmp）
                        _ => {
                            println!("  [Other Socket Type]");
                        }
                    }
                }
                drop(sockets);*/
            let process_inner = files.exclusive_access();
            for fd in 0..limit {
                let in_read = (readfds & (1usize << fd)) != 0;
                let in_write = (writefds & (1usize << fd)) != 0;
                if in_read || in_write {
                    if let Some(fd_file) = &process_inner.fds[fd].file {
                        if fd_file.is_socket() {
                            if let Some(tcp_wrapper) = fd_file
                                .as_any()
                                .downcast_ref::<crate::net::socket::TcpSocket>()
                            {
                                let r_status = fd_file.readable();
                                let w_status = fd_file.writable();
                                let mut sockets = crate::net::SOCKET_SET.exclusive_access();
                                let socket = sockets
                                    .get_mut::<smoltcp::socket::tcp::Socket>(tcp_wrapper.handle);

                                drop(sockets);

                                if in_read && r_status {
                                    ready_readfds |= 1usize << fd;
                                    ready_count += 1;
                                }
                                if in_write && w_status {
                                    ready_writefds |= 1usize << fd;
                                    ready_count += 1;
                                }
                            } else if let Some(_udp_wrapper) = fd_file
                                .as_any()
                                .downcast_ref::<crate::net::socket::UdpSocket>(
                            ) {
                                let r_status = fd_file.readable();
                                let w_status = fd_file.writable();
                                if in_read && r_status {
                                    ready_readfds |= 1usize << fd;
                                    ready_count += 1;
                                }
                                if in_write && w_status {
                                    ready_writefds |= 1usize << fd;
                                    ready_count += 1;
                                }
                            }
                        } else {
                            let r_status = fd_file.ready_to_read();
                            let w_status = fd_file.ready_to_write();

                            if in_read && r_status {
                                ready_readfds |= 1usize << fd;
                                ready_count += 1;
                            }
                            if in_write && w_status {
                                ready_writefds |= 1usize << fd;
                                ready_count += 1;
                            }
                        }
                    }
                }
            }
        }
        // 如果有就绪或者超时，清理队列后直接返回
        let is_timeout = has_timeout && crate::timer::get_time_ms() >= deadline_ms;
        if ready_count > 0 || is_timeout {
            // 返回前必须把自己从等待队列清理掉
            let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
            let process_inner = files.exclusive_access();
            let tid = task.gettid();
            for fd in 0..limit {
                let in_read = (readfds & (1usize << fd)) != 0;
                let in_write = (writefds & (1usize << fd)) != 0;
                if in_read || in_write {
                    if let Some(fd_file) = &process_inner.fds[fd].file {
                        let handles = if let Some(tcp) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::TcpSocket>(
                        ) {
                            let mut handles = alloc::vec![tcp.handle];
                            if tcp.is_listener.load(Ordering::SeqCst) {
                                handles.extend(tcp.backlog_handles.lock().iter().copied());
                            }
                            handles
                        } else if let Some(udp) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::UdpSocket>()
                        {
                            alloc::vec![udp.handle]
                        } else {
                            alloc::vec![]
                        };

                        for handle in handles {
                            if let Some(socket_wait) = queues.get(&handle) {
                                if in_read {
                                    socket_wait.rx_queue.exclusive_access().remove_by_tid(tid);
                                }
                                if in_write {
                                    socket_wait.tx_queue.exclusive_access().remove_by_tid(tid);
                                }
                            }
                        }
                    }
                }
            }
            drop(process_inner);
            drop(queues);
            if ready_count > 0 {
                // 写入用户态态指针
                if readfds_ptr as usize != 0
                    && !crate::mm::try_translated_write(&mm, readfds_ptr, ready_readfds)
                {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
                if writefds_ptr as usize != 0
                    && !crate::mm::try_translated_write(&mm, writefds_ptr, ready_writefds)
                {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
                if exceptfds_ptr as usize != 0
                    && !crate::mm::try_translated_write(&mm, exceptfds_ptr, ready_exceptfds)
                {
                    return crate::syscall::errno::Errno::EFAULT.as_isize();
                }
                return ready_count as isize;
            } else {
                // 超时返回
                if readfds_ptr as usize != 0 {
                    crate::mm::try_translated_write(&mm, readfds_ptr, 0);
                }
                if writefds_ptr as usize != 0 {
                    crate::mm::try_translated_write(&mm, writefds_ptr, 0);
                }
                if exceptfds_ptr as usize != 0 {
                    crate::mm::try_translated_write(&mm, exceptfds_ptr, 0);
                }
                return 0;
            }
        }
        // 被 net_poll 唤醒，让出 CPU
        crate::task::suspend_current_and_run_next();
        // 下一轮循环的起点，清理掉上次入队的记录，防止重复通知和内存泄漏
        {
            let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
            let process_inner = files.exclusive_access();
            let tid = task.gettid();

            for fd in 0..limit {
                let in_read = (readfds & (1usize << fd)) != 0;
                let in_write = (writefds & (1usize << fd)) != 0;
                if in_read || in_write {
                    if let Some(fd_file) = &process_inner.fds[fd].file {
                        let handles = if let Some(tcp) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::TcpSocket>(
                        ) {
                            let mut handles = alloc::vec![tcp.handle];
                            if tcp.is_listener.load(Ordering::SeqCst) {
                                handles.extend(tcp.backlog_handles.lock().iter().copied());
                            }
                            handles
                        } else if let Some(udp) = fd_file
                            .as_any()
                            .downcast_ref::<crate::net::socket::UdpSocket>()
                        {
                            alloc::vec![udp.handle]
                        } else {
                            alloc::vec![]
                        };

                        for handle in handles {
                            if let Some(socket_wait) = queues.get(&handle) {
                                if in_read {
                                    socket_wait.rx_queue.exclusive_access().remove_by_tid(tid);
                                }
                                if in_write {
                                    socket_wait.tx_queue.exclusive_access().remove_by_tid(tid);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
