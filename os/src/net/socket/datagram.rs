use super::*;
lazy_static! {
    static ref LOCAL_UDP_SOCKETS: Mutex<BTreeMap<u16, Arc<Mutex<VecDeque<(IpEndpoint, Vec<u8>)>>>>> =
        Mutex::new(BTreeMap::new());
}
pub struct UdpSocket {
    pub handle: smoltcp::iface::SocketHandle,
    //远端地址队列
    pub remote_ep: Mutex<Option<IpEndpoint>>,
    pub local_port: Mutex<Option<u16>>,
    pub read_waiters: Arc<crate::sync::MPSafeCell<crate::sync::WaitQueue>>,
    pub write_waiters: Arc<crate::sync::MPSafeCell<crate::sync::WaitQueue>>,
    pub recv_timeout: spin::Mutex<Option<core::time::Duration>>,
}
impl Drop for UdpSocket {
    fn drop(&mut self) {
        crate::process::scheduler::wait::wake_up_all(&self.read_waiters);
        crate::process::scheduler::wait::wake_up_all(&self.write_waiters);
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
        sockets.remove(self.handle);
        queues.remove(&self.handle);
        drop(queues);
        drop(sockets);
        crate::net::net_poll();
    }
}
impl UdpSocket {
    pub fn local_endpoint(&self) -> smoltcp::wire::IpListenEndpoint {
        SOCKET_SET
            .exclusive_access()
            .get::<udp::Socket>(self.handle)
            .endpoint()
    }

    pub fn new() -> Self {
        // 分配 16 个包的元数据空间，和 16KB 的数据缓存空间
        let rx_buffer =
            udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 16384]);
        let tx_buffer =
            udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 16], vec![0; 16384]);
        let socket = udp::Socket::new(rx_buffer, tx_buffer);
        let wait_queues = crate::net::SocketWaitQueue::new();
        let rx_waiters = wait_queues.rx_queue.clone();
        let tx_waiters = wait_queues.tx_queue.clone();
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
        let handle = sockets.add(socket);
        queues.insert(handle, wait_queues);
        drop(queues);
        drop(sockets);
        Self {
            handle,
            remote_ep: Mutex::new(None),
            local_port: Mutex::new(None),
            read_waiters: rx_waiters,
            write_waiters: tx_waiters,
            recv_timeout: spin::Mutex::new(None),
        }
    }
    pub fn bind(&self, port: u16) -> isize {
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let socket = sockets.get_mut::<udp::Socket>(self.handle);
        let mut actual_port = port;
        if actual_port == 0 {
            actual_port = (crate::arch::timer::get_time_us() % 16384 + 49152) as u16;
        }
        match socket.bind(actual_port) {
            Ok(_) => {
                *self.local_port.lock() = Some(actual_port);
                0
            }
            Err(_) => crate::errno::Errno::EADDRINUSE.as_isize(),
        }
    }
    pub fn connect(&self, remote_ep: IpEndpoint) -> isize {
        let mut remote = self.remote_ep.lock();
        *remote = Some(remote_ep);
        let mut port_lock = self.local_port.lock();
        if port_lock.is_none() {
            // 分配临时端口
            let ephemeral_port = (crate::arch::timer::get_time_us() % 16384 + 49152) as u16;
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::udp::Socket>(self.handle);
            if socket.bind(ephemeral_port).is_ok() {
                *port_lock = Some(ephemeral_port);
            }
        }
        0
    }
    pub fn disconnect(&self) -> isize {
        let mut remote = self.remote_ep.lock();
        *remote = None;
        0
    }
    pub fn sendto(&self, buf: &[u8], remote_ep: IpEndpoint) -> isize {
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let socket = sockets.get_mut::<udp::Socket>(self.handle);
        if !socket.can_send() {
            return crate::errno::Errno::EAGAIN.as_isize();
        }
        match socket.send_slice(buf, remote_ep) {
            Ok(_) => buf.len() as isize,
            Err(udp::SendError::BufferFull) => crate::errno::Errno::EAGAIN.as_isize(),
            Err(udp::SendError::Unaddressable) => crate::errno::Errno::EDESTADDRREQ.as_isize(),
        }
    }
    /// 处理 UdpMetadata，提取真实 Endpoint
    pub fn recvfrom(&self, buf: &mut [u8]) -> Option<(usize, IpEndpoint)> {
        let mut sockets = crate::net::SOCKET_SET.exclusive_access();
        let socket = sockets.get_mut::<smoltcp::socket::udp::Socket>(self.handle);
        if !socket.can_recv() {
            return None; // 暂无数据
        }
        match socket.recv() {
            Ok((data, meta)) => {
                let copy_len = usize::min(buf.len(), data.len());
                buf[..copy_len].copy_from_slice(&data[..copy_len]);
                Some((copy_len, meta.endpoint))
            }
            Err(e) => {
                let fallback_endpoint = smoltcp::wire::IpEndpoint {
                    addr: smoltcp::wire::IpAddress::v4(0, 0, 0, 0),
                    port: 0,
                };
                return Some((0, fallback_endpoint));
            }
        }
    }
}
// 实现 File trait，使其能放进系统的 fd_table 中
impl File for UdpSocket {
    fn readable(&self) -> bool {
        true
    }
    fn writable(&self) -> bool {
        true
    }
    fn poll(&self, interests: PollEvents) -> PollEvents {
        let sockets = SOCKET_SET.exclusive_access();
        let Some((_, smoltcp::socket::Socket::Udp(socket))) =
            sockets.iter().find(|(handle, _)| *handle == self.handle)
        else {
            return interests.ready(true, false) | PollEvents::HUP;
        };
        interests.ready(socket.can_recv(), socket.can_send())
    }
    fn poll_wait_queues(&self, interests: PollEvents) -> Vec<PollQueue> {
        let mut queues = Vec::new();
        if interests.contains(PollEvents::IN) {
            if let Some(queue) = socket_poll_wait_queue(self.handle, false) {
                queues.push(queue);
            }
        }
        if interests.contains(PollEvents::OUT) {
            if let Some(queue) = socket_poll_wait_queue(self.handle, true) {
                if !queues.iter().any(|existing| Arc::ptr_eq(existing, &queue)) {
                    queues.push(queue);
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
        loop {
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::udp::Socket>(self.handle);
            if socket.can_recv() {
                // 注意这里分配的临时缓冲区大小要足够容纳一个 UDP 报文
                let mut temp_buf = alloc::vec![0u8; 16384];
                match socket.recv_slice(&mut temp_buf) {
                    Ok((recv_len, _meta)) => {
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
                    Err(_) => {} // 如果出现异常，跳过，去下面尝试挂起
                }
            }
            // 没读到数据，准备阻塞
            drop(sockets);
            crate::net::net_poll();

            if nonblock {
                return Err(Errno::EAGAIN);
            }
            let queues = crate::net::SOCKET_WAIT_QUEUES.lock();
            if let Some(socket_wait) = queues.get(&self.handle) {
                let rx_queue = socket_wait.rx_queue.clone();
                drop(queues);
                crate::task::block_current_and_run_next(&rx_queue);
                let mut queues = crate::net::SOCKET_WAIT_QUEUES.lock();
                if let Some(socket_wait) = queues.get(&self.handle) {
                    let mut rx_guard = socket_wait.rx_queue.exclusive_access();
                    rx_guard.remove_by_tid(crate::task::current_task().unwrap().gettid());
                }
                drop(queues);
            } else {
                drop(queues);
                crate::task::suspend_current_and_run_next();
            }
        }
    }
    fn write(&self, buf: UserBuffer, flags: OpenFlags) -> Result<usize, Errno> {
        let nonblock = flags.contains(OpenFlags::NONBLOCK);
        // 先把用户缓冲区的数据拷贝出来，避免在 loop 里面反复拷贝
        let mut temp_buf = alloc::vec![0u8; buf.len()];
        let mut current = 0;
        for buffer in buf.segments() {
            let copy_len = buffer.len();
            temp_buf[current..current + copy_len].copy_from_slice(buffer);
            current += copy_len;
        }

        let remote = *self.remote_ep.lock();
        if remote.is_none() {
            return Err(Errno::EDESTADDRREQ);
        }
        let remote_ep = remote.unwrap();
        loop {
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::udp::Socket>(self.handle);
            if socket.can_send() {
                match socket.send_slice(&temp_buf, remote_ep) {
                    Ok(_) => {
                        let len = temp_buf.len();
                        drop(sockets);
                        crate::net::net_poll();
                        return Ok(len);
                    }
                    Err(e) => {
                        warn!("[Debug Write] Send failed! Error: {:?}", e);
                    }
                }
            }
            drop(sockets);
            crate::net::net_poll();
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            let queues = crate::net::SOCKET_WAIT_QUEUES.lock();
            if let Some(socket_wait) = queues.get(&self.handle) {
                let tx_queue = socket_wait.tx_queue.clone();
                drop(queues);
                crate::task::block_current_and_run_next(&tx_queue);
            } else {
                drop(queues);
                crate::task::suspend_current_and_run_next();
            }
        }
    }

    fn get_stat(&self) -> Stat {
        Stat {
            dev: 0,
            ino: 0,
            mode: 0o140000 | 0o666, // 标记为 Socket 类型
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
