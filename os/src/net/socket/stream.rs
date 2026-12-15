use super::*;
pub struct TcpSocket {
    pub handle: SocketHandle,
    /// smoltcp 的单个 TCP socket 只能承接一条握手；监听 socket 使用
    /// 多个同端口 handle 实现 listen(2) backlog。
    pub backlog_handles: Mutex<Vec<SocketHandle>>,
    // 暂存 bind 分配或指定的本地端口
    pub local_port: Mutex<Option<u16>>,
    pub read_waiters: Arc<crate::sync::MPSafeCell<WaitQueue>>,
    pub is_listener: AtomicBool,
}

impl TcpSocket {
    fn allocate_handle() -> SocketHandle {
        let rx_buffer = SocketBuffer::new(vec![0; 8192]);
        let tx_buffer = SocketBuffer::new(vec![0; 8192]);
        let socket = TcpSocketSmol::new(rx_buffer, tx_buffer);
        // 注册 handle 与等待队列时保持与 net_poll 相同的锁顺序。
        // 否则 net_poll 可能在 add 和 insert 之间看到一个 Closed 且无队列的
        // socket，把它当作孤儿删除，随后首次 get(handle) 就会 panic。
        let mut sockets = SOCKET_SET.exclusive_access();
        let mut queues = SOCKET_WAIT_QUEUES.lock();
        let handle = sockets.add(socket);
        queues.insert(handle, SocketWaitQueue::new());
        drop(queues);
        drop(sockets);
        handle
    }

    pub fn new() -> Self {
        let handle = Self::allocate_handle();
        let waiters = Arc::new(crate::sync::MPSafeCell::new(WaitQueue::new()));
        Self {
            handle,
            backlog_handles: Mutex::new(Vec::new()),
            local_port: Mutex::new(None),
            read_waiters: waiters,
            is_listener: AtomicBool::new(false),
        }
    }

    pub fn add_backlog_listener(&self, port: u16) -> Result<(), ()> {
        let handle = Self::allocate_handle();
        let listen_result = {
            let mut sockets = SOCKET_SET.exclusive_access();
            sockets.get_mut::<TcpSocketSmol>(handle).listen(port)
        };
        if listen_result.is_err() {
            let mut sockets = SOCKET_SET.exclusive_access();
            let mut queues = SOCKET_WAIT_QUEUES.lock();
            sockets.remove(handle);
            queues.remove(&handle);
            return Err(());
        }
        self.backlog_handles.lock().push(handle);
        Ok(())
    }

    pub fn from_accepted_handle(handle: SocketHandle) -> Self {
        Self {
            handle,
            backlog_handles: Mutex::new(Vec::new()),
            local_port: Mutex::new(None),
            read_waiters: Arc::new(crate::sync::MPSafeCell::new(WaitQueue::new())),
            is_listener: AtomicBool::new(false),
        }
    }
    pub fn state(&self) -> State {
        SOCKET_SET
            .exclusive_access()
            .get::<TcpSocketSmol>(self.handle)
            .state()
    }

    pub fn listen(&self, port: u16) -> Result<(), Errno> {
        SOCKET_SET
            .exclusive_access()
            .get_mut::<TcpSocketSmol>(self.handle)
            .listen(port)
            .map_err(|_| Errno::EINVAL)
    }

    /// 在同一次加锁下读取连接状态和端点，不把 socket 引用带出网络层。
    pub fn pending_connection(&self) -> (State, Option<(SocketHandle, u16, Option<IpEndpoint>)>) {
        let sockets = SOCKET_SET.exclusive_access();
        let backlog = self.backlog_handles.lock();
        let mut state = State::Listen;
        for handle in core::iter::once(self.handle).chain(backlog.iter().copied()) {
            let socket = sockets.get::<TcpSocketSmol>(handle);
            state = socket.state();
            if matches!(
                state,
                State::Established | State::SynReceived | State::CloseWait
            ) {
                return (
                    state,
                    Some((
                        handle,
                        socket.local_endpoint().map_or(0, |ep| ep.port),
                        socket.remote_endpoint(),
                    )),
                );
            }
        }
        (state, None)
    }

    pub fn disconnect(&self) {
        let mut sockets = SOCKET_SET.exclusive_access();
        let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(self.handle);
        socket.close();
    }
    pub fn local_endpoint(&self) -> Option<smoltcp::wire::IpEndpoint> {
        let sockets = SOCKET_SET.exclusive_access();
        let socket = sockets.get::<smoltcp::socket::tcp::Socket>(self.handle);
        socket.local_endpoint()
    }
    pub fn remote_endpoint(&self) -> Option<smoltcp::wire::IpEndpoint> {
        let sockets = crate::net::SOCKET_SET.exclusive_access();
        let socket = sockets.get::<smoltcp::socket::tcp::Socket>(self.handle);
        socket.remote_endpoint()
    }
    pub fn connect(&self, remote_ep: smoltcp::wire::IpEndpoint) -> isize {
        let is_loopback = match remote_ep.addr {
            smoltcp::wire::IpAddress::Ipv4(v4) => v4.as_bytes()[0] == 127,
            _ => false,
        };
        let mut port_lock = self.local_port.lock();
        let local_port = if let Some(p) = *port_lock {
            p
        } else {
            let new_port = (crate::arch::timer::get_time_us() % 16384 + 49152) as u16;
            *port_lock = Some(new_port);
            new_port
        };

        // net_poll 的顺序是 interface -> SOCKET_SET。这里必须保持相同顺序；
        // 旧实现先锁 SOCKET_SET 再锁 LO_IFACE，会与 accept 中的 net_poll

        let res = if is_loopback {
            let mut lo_iface = crate::net::LO_IFACE.exclusive_access();
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(self.handle);
            socket.connect(lo_iface.context(), remote_ep, local_port)
        } else {
            let mut eth_iface = crate::net::NET_IFACE.exclusive_access();
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(self.handle);
            socket.connect(eth_iface.context(), remote_ep, local_port)
        };
        let connect_status = match res {
            Ok(_) => 0,
            Err(_) => crate::errno::Errno::ECONNREFUSED.as_isize(),
        };
        // 这里只启动握手。阻塞等待、网络轮询和信号中断由 sys_connect
        // 统一处理，避免在 socket 层形成无法被 timeout/kill 打断的循环。
        connect_status
    }
}
impl Drop for TcpSocket {
    fn drop(&mut self) {
        let mut poll_waiters = Vec::new();
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
        let mut orphaned_tcp = crate::net::ORPHANED_TCP_SOCKETS.lock();
        let mut handles = self.backlog_handles.lock();
        handles.push(self.handle);
        for handle in handles.drain(..) {
            if let Some(waiters) = queues.get(&handle) {
                poll_waiters.push((waiters.rx_queue.clone(), waiters.tx_queue.clone()));
            }
            let exists = sockets.iter().any(|(h, _)| h == handle);
            if exists {
                let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                let state = socket.state();
                if matches!(state, State::Closed | State::Listen) {
                    sockets.remove(handle);
                    orphaned_tcp.remove(&handle);
                } else {
                    // close() 会先排空发送缓冲区再发送 FIN。不能在这里直接
                    // remove handle，否则对端可能永远收不到 EOF，只能等 timeout。
                    socket.close();
                    orphaned_tcp.insert(handle);
                }
            }
            // 文件对象已经消失，不会再有新的 syscall 等待；后续只由
            // net_poll 推进协议状态并在 Closed 后回收 handle。
            queues.remove(&handle);
        }
        drop(orphaned_tcp);
        drop(queues);
        drop(sockets);
        for (rx, tx) in poll_waiters {
            crate::process::scheduler::wait::wake_up_all(&rx);
            crate::process::scheduler::wait::wake_up_all(&tx);
        }
        crate::net::net_poll();
    }
}
impl File for TcpSocket {
    fn readable(&self) -> bool {
        true
    }
    fn writable(&self) -> bool {
        true
    }

    fn poll(&self, interests: PollEvents) -> PollEvents {
        let sockets = SOCKET_SET.exclusive_access();
        let Some((_, smoltcp::socket::Socket::Tcp(socket))) =
            sockets.iter().find(|(handle, _)| *handle == self.handle)
        else {
            return interests.ready(true, false) | PollEvents::HUP;
        };
        let listener = self.is_listener.load(core::sync::atomic::Ordering::SeqCst);
        let readable = if listener && interests.contains(PollEvents::IN) {
            let backlog = self.backlog_handles.lock();
            sockets.iter().any(|(handle, socket)| {
                (handle == self.handle || backlog.contains(&handle))
                    && matches!(socket, smoltcp::socket::Socket::Tcp(tcp)
                        if matches!(tcp.state(), State::Established | State::SynReceived | State::CloseWait))
            })
        } else {
            socket.state() != State::Listen
                && (socket.can_recv()
                    || !socket.may_recv()
                    || matches!(
                        socket.state(),
                        State::CloseWait
                            | State::Closed
                            | State::TimeWait
                            | State::LastAck
                            | State::Closing
                    ))
        };
        let mut events = interests.ready(readable, socket.can_send() || !socket.may_send());
        events.set(
            PollEvents::HUP,
            !listener && !socket.may_recv() && !socket.may_send(),
        );
        events
    }

    fn poll_wait_queues(&self, interests: PollEvents) -> Vec<PollQueue> {
        let mut queues = Vec::new();
        let mut handles = vec![self.handle];
        if self.is_listener.load(core::sync::atomic::Ordering::SeqCst) {
            handles.extend(self.backlog_handles.lock().iter().copied());
        }
        if interests.contains(PollEvents::IN) {
            for handle in handles.iter().copied() {
                if let Some(queue) = socket_poll_wait_queue(handle, false) {
                    if !queues.iter().any(|existing| Arc::ptr_eq(existing, &queue)) {
                        queues.push(queue);
                    }
                }
            }
        }
        if interests.contains(PollEvents::OUT) {
            for handle in handles.iter().copied() {
                if let Some(queue) = socket_poll_wait_queue(handle, true) {
                    if !queues.iter().any(|existing| Arc::ptr_eq(existing, &queue)) {
                        queues.push(queue);
                    }
                }
            }
        }
        if queues.is_empty() {
            if let Some(queue) = socket_poll_wait_queue(self.handle, false) {
                queues.push(queue);
            }
        }
        queues
    }
    fn read(&self, mut buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> {
        if buf.len() == 0 {
            return Ok(0);
        }
        loop {
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(self.handle);
            let state = socket.state();

            if socket.can_recv() {
                let mut temp_buf = vec![0u8; buf.len()];
                match socket.recv_slice(&mut temp_buf) {
                    Ok(recv_len) if recv_len > 0 => {
                        let mut current = 0;
                        for buffer in buf.segments_mut() {
                            let copy_len = buffer.len().min(recv_len.saturating_sub(current));
                            if copy_len == 0 {
                                break;
                            }
                            buffer[..copy_len]
                                .copy_from_slice(&temp_buf[current..current + copy_len]);
                            current += copy_len;
                            if current == recv_len {
                                break;
                            }
                        }
                        drop(sockets);
                        crate::net::net_poll();
                        return Ok(current);
                    }
                    Ok(_) => {
                        drop(sockets);
                        return Ok(0);
                    }
                    Err(smoltcp::socket::tcp::RecvError::Finished) => {
                        drop(sockets);
                        return Ok(0);
                    }
                    Err(_e) => {
                        drop(sockets);
                        return Err(Errno::ENOTCONN);
                    }
                }
            } else if !socket.may_recv()
                || matches!(
                    state,
                    State::CloseWait
                        | State::Closed
                        | State::TimeWait
                        | State::LastAck
                        | State::Closing
                )
            {
                drop(sockets);
                return Ok(0);
            }
            drop(sockets);
            crate::net::net_poll();
            crate::timer::check_timers();
            let interrupting_signals = crate::task::SignalFlags::SIGALRM
                | crate::task::SignalFlags::SIGTERM
                | crate::task::SignalFlags::SIGINT
                | crate::task::SignalFlags::SIGKILL;
            if get_pending_signals().intersects(interrupting_signals) {
                return Err(Errno::EINTR);
            }
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            crate::task::suspend_current_and_run_next();
        }
    }

    fn write(&self, buf: UserBuffer, flags: OpenFlags) -> Result<usize, Errno> {
        let nonblock = flags.contains(OpenFlags::NONBLOCK);
        if buf.len() == 0 {
            return Ok(0);
        }
        let mut temp_buf = vec![0u8; buf.len()];
        let mut current = 0;
        for buffer in buf.segments() {
            let copy_len = buffer.len();
            temp_buf[current..current + copy_len].copy_from_slice(buffer);
            current += copy_len;
        }
        loop {
            crate::net::net_poll();
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(self.handle);
            if !socket.may_send() {
                drop(sockets);
                return Err(Errno::EPIPE);
            }
            if socket.can_send() {
                let write_len = socket.send_slice(&temp_buf).map_err(|_| Errno::EPIPE)?;
                if write_len > 0 {
                    drop(sockets);
                    crate::net::net_poll();
                    return Ok(write_len);
                }
            }
            drop(sockets);
            crate::net::net_poll();
            crate::timer::check_timers();
            let interrupting_signals = crate::task::SignalFlags::SIGALRM
                | crate::task::SignalFlags::SIGTERM
                | crate::task::SignalFlags::SIGINT
                | crate::task::SignalFlags::SIGKILL;
            if get_pending_signals().intersects(interrupting_signals) {
                return Err(Errno::EINTR);
            }

            // 让出 CPU，等待下一轮调度回来继续尝试发送
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            crate::task::suspend_current_and_run_next();
        }
    }

    fn get_stat(&self) -> Stat {
        Stat {
            dev: 0,
            ino: 0,
            mode: 0o140000 | 0o666,
            nlink: 1,
            uid: 0,
            gid: 0,
            rdev: 0,
            __pad: 0,
            size: 0,
            blksize: 0,
            __pad2: 0,
            blocks: 0,
            atime_sec: 0,
            atime_nsec: 0,
            mtime_sec: 0,
            mtime_nsec: 0,
            ctime_sec: 0,
            ctime_nsec: 0,
            __unused: [0; 2],
        }
    }
}
