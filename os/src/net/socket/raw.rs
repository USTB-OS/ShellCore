use super::*;
pub struct RawSocket {
    pub handle: SocketHandle,
    /// IP protocol bound to this raw socket
    pub protocol: u8,
    pub local_rx_buffer: Arc<Mutex<VecDeque<Vec<u8>>>>,
    pub read_waiters: Arc<crate::sync::MPSafeCell<crate::sync::WaitQueue>>,
    pub write_waiters: Arc<crate::sync::MPSafeCell<crate::sync::WaitQueue>>,
}

impl RawSocket {
    /// protocol 对应 IP 层协议号，例如 IPPROTO_ICMP = 1
    pub fn new(protocol: u8) -> Self {
        // 分配接收和发送缓冲区，需携带 Metadata 以保存报文边界
        let rx_buffer = RawPacketBuffer::new(vec![RawPacketMetadata::EMPTY; 32], vec![0; 8192]);
        let tx_buffer = RawPacketBuffer::new(vec![RawPacketMetadata::EMPTY; 32], vec![0; 8192]);

        // 创建 smoltcp 的 Raw Socket，绑定到 IPv4 和指定的协议号
        let socket = RawSocketSmol::new(
            IpVersion::Ipv4,
            IpProtocol::from(protocol),
            rx_buffer,
            tx_buffer,
        );

        let wait_queues = crate::net::SocketWaitQueue::new();
        let rx_waiters = wait_queues.rx_queue.clone();
        let tx_waiters = wait_queues.tx_queue.clone();
        let mut sockets = SOCKET_SET.exclusive_access();
        let mut queues = SOCKET_WAIT_QUEUES.lock();
        let handle = sockets.add(socket);
        queues.insert(handle, wait_queues);
        drop(queues);
        drop(sockets);
        Self {
            handle,
            protocol,
            // 初始化环回队列
            local_rx_buffer: Arc::new(Mutex::new(VecDeque::new())),
            read_waiters: rx_waiters,
            write_waiters: tx_waiters,
        }
    }

    pub fn send_packet(&self, mut data: Vec<u8>) -> usize {
        let total_len = data.len();
        if data.len() >= 20 {
            let dst_ip_bytes = [data[16], data[17], data[18], data[19]];
            let is_local = dst_ip_bytes[0] == 127 || {
                let iface = crate::net::NET_IFACE.exclusive_access();
                iface.ip_addrs().iter().any(|cidr| {
                    let smoltcp::wire::IpAddress::Ipv4(ipv4) = cidr.address();
                    ipv4.0 == dst_ip_bytes
                })
            };
            if is_local {
                if data[9] == 1 {
                    let ihl = (data[0] & 0x0f) as usize * 4;
                    if data.len() >= ihl + 8 && data[ihl] == 8 {
                        for i in 0..4 {
                            data.swap(12 + i, 16 + i);
                        }
                        data[ihl] = 0;
                        data[ihl + 2] = 0;
                        data[ihl + 3] = 0;
                        let mut sum = 0u32;
                        let mut offset = ihl;
                        while offset < data.len() {
                            let word = if offset + 1 < data.len() {
                                ((data[offset] as u32) << 8) | data[offset + 1] as u32
                            } else {
                                (data[offset] as u32) << 8
                            };
                            sum = sum.wrapping_add(word);
                            offset += 2;
                        }
                        while (sum >> 16) != 0 {
                            sum = (sum & 0xffff) + (sum >> 16);
                        }
                        data[ihl + 2..ihl + 4].copy_from_slice(&(!(sum as u16)).to_be_bytes());
                    }
                }
                self.local_rx_buffer.lock().push_back(data);
                crate::process::scheduler::wait::wake_up_all(&self.read_waiters);
                return total_len;
            }
        }

        let mut sockets = SOCKET_SET.exclusive_access();
        let socket = sockets.get_mut::<RawSocketSmol>(self.handle);
        if socket.can_send() && socket.send_slice(&data).is_ok() {
            total_len
        } else {
            0
        }
    }

    pub fn try_recv_packet(&self, output: &mut [u8]) -> Option<(usize, [u8; 4])> {
        let packet = if let Some(packet) = self.local_rx_buffer.lock().pop_front() {
            packet
        } else {
            let mut sockets = SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<RawSocketSmol>(self.handle);
            if !socket.can_recv() {
                return None;
            }
            socket.recv().ok()?.to_vec()
        };
        let source = if packet.len() >= 20 && packet[0] >> 4 == 4 {
            [packet[12], packet[13], packet[14], packet[15]]
        } else {
            [0; 4]
        };
        let length = output.len().min(packet.len());
        output[..length].copy_from_slice(&packet[..length]);
        Some((length, source))
    }
}

impl File for RawSocket {
    fn readable(&self) -> bool {
        true
    }
    fn writable(&self) -> bool {
        true
    }
    fn poll(&self, interests: PollEvents) -> PollEvents {
        let local_ready = !self.local_rx_buffer.lock().is_empty();
        let sockets = SOCKET_SET.exclusive_access();
        let Some((_, smoltcp::socket::Socket::Raw(socket))) =
            sockets.iter().find(|(handle, _)| *handle == self.handle)
        else {
            return interests.ready(true, false) | PollEvents::HUP;
        };
        interests.ready(local_ready || socket.can_recv(), socket.can_send())
    }
    fn poll_wait_queues(&self, interests: PollEvents) -> Vec<PollQueue> {
        let mut queues = Vec::new();
        if interests.contains(PollEvents::IN) {
            queues.push(self.read_waiters.clone());
        }
        if interests.contains(PollEvents::OUT)
            && !queues
                .iter()
                .any(|existing| Arc::ptr_eq(existing, &self.write_waiters))
        {
            queues.push(self.write_waiters.clone());
        }
        if queues.is_empty() {
            queues.push(self.read_waiters.clone());
        }
        queues
    }

    fn read(&self, mut buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> {
        loop {
            // 优先检查有没有本地环回的包
            let mut local_queue = self.local_rx_buffer.lock();
            if let Some(packet) = local_queue.pop_front() {
                let len = packet.len();
                let mut current = 0;
                for buffer in buf.segments_mut() {
                    let copy_len = buffer.len().min(len.saturating_sub(current));
                    if copy_len == 0 {
                        break;
                    }
                    buffer[..copy_len].copy_from_slice(&packet[current..current + copy_len]);
                    current += copy_len;
                    if current == len {
                        break;
                    }
                }
                return Ok(current);
            }
            drop(local_queue);
            // 获取全局 sockets 锁去检查数据
            let mut sockets = SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<RawSocketSmol>(self.handle);

            if socket.can_recv() {
                if let Ok(recv_slice) = socket.recv() {
                    let len = recv_slice.len();
                    let mut current = 0;
                    // 分散读：将底层的 IP 报文拷贝到用户态的 IoVec 数组中
                    for buffer in buf.segments_mut() {
                        let copy_len = buffer.len().min(len.saturating_sub(current));
                        if copy_len == 0 {
                            break;
                        }
                        buffer[..copy_len]
                            .copy_from_slice(&recv_slice[current..current + copy_len]);
                        current += copy_len;
                        if current == len {
                            break;
                        }
                    }
                    return Ok(current);
                }
            }
            drop(sockets);
            crate::net::net_poll();
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            crate::task::block_current_and_run_next(&self.read_waiters);
        }
    }

    fn write(&self, buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        let total_len = buf.len();
        let mut data = vec![0u8; total_len];
        let mut current = 0;
        for buffer in buf.segments() {
            let copy_len = buffer.len();
            data[current..current + copy_len].copy_from_slice(buffer);
            current += copy_len;
        }

        match self.send_packet(data) {
            0 if total_len != 0 => Err(Errno::EAGAIN),
            n => Ok(n),
        }
    }

    fn get_stat(&self) -> Stat {
        Stat {
            dev: 0,
            ino: 0,
            mode: 0o140000 | 0o666, // 标记为 Socket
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
