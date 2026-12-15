use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnixSocketType {
    Stream,
    Datagram,
}

const UNIX_SOCKET_RECV_LIMIT: usize = 64 * 1024;

/// 套接字持有过滤器本身，关闭或复用原来的 fd 不改变绑定关系。
pub trait SocketFilter: Send + Sync {
    fn run(&self) -> Result<isize, Errno>;
}

struct UnixSocketInner {
    recv_queue: VecDeque<Vec<u8>>,
    recv_bytes: usize,
    peer: Option<Weak<Mutex<UnixSocketInner>>>,
    attached_prog: Option<Arc<dyn SocketFilter>>,
    socket_type: UnixSocketType,
    poll_waiters: Arc<MPSafeCell<WaitQueue>>,
}

pub struct UnixSocket {
    inner: Arc<Mutex<UnixSocketInner>>,
}

impl UnixSocket {
    pub fn pair(socket_type: UnixSocketType) -> (Self, Self) {
        let left = Arc::new(Mutex::new(UnixSocketInner {
            recv_queue: VecDeque::new(),
            recv_bytes: 0,
            peer: None,
            attached_prog: None,
            socket_type,
            poll_waiters: Arc::new(MPSafeCell::new(WaitQueue::new())),
        }));
        let right = Arc::new(Mutex::new(UnixSocketInner {
            recv_queue: VecDeque::new(),
            recv_bytes: 0,
            peer: None,
            attached_prog: None,
            socket_type,
            poll_waiters: Arc::new(MPSafeCell::new(WaitQueue::new())),
        }));
        left.lock().peer = Some(Arc::downgrade(&right));
        right.lock().peer = Some(Arc::downgrade(&left));
        (Self { inner: left }, Self { inner: right })
    }

    pub fn attach_filter(&self, filter: Arc<dyn SocketFilter>) {
        self.inner.lock().attached_prog = Some(filter);
    }
}

fn wake_unix_socket_poll_waiters(inner: &Arc<Mutex<UnixSocketInner>>) {
    let waiters = inner.lock().poll_waiters.clone();
    crate::process::scheduler::wait::wake_up_all(&waiters);
}

impl Drop for UnixSocket {
    fn drop(&mut self) {
        let peer = self.inner.lock().peer.as_ref().and_then(Weak::upgrade);
        if let Some(peer) = peer {
            // The peer observes the dropped endpoint as EOF/HUP.
            wake_unix_socket_poll_waiters(&peer);
        }
    }
}

impl File for UnixSocket {
    fn readable(&self) -> bool {
        true
    }
    fn writable(&self) -> bool {
        true
    }

    fn read(&self, mut buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> {
        if buf.len() == 0 {
            return Ok(0);
        }
        //修改语义为轮询式读取：如果当前没有数据可读，就让出 CPU 给其他进程，等被唤醒后再来尝试读取。
        let (packet, peer) = loop {
            let mut inner = self.inner.lock();
            if let Some(packet) = inner.recv_queue.pop_front() {
                inner.recv_bytes = inner.recv_bytes.saturating_sub(packet.len());
                let peer = inner.peer.as_ref().and_then(Weak::upgrade);
                break (packet, peer);
            }
            let peer_closed = inner.peer.as_ref().and_then(Weak::upgrade).is_none();
            drop(inner);

            if peer_closed {
                return Ok(0);
            }
            if check_pending_signal() {
                return Err(Errno::EINTR);
            }
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            suspend_current_and_run_next();
        };

        // Consuming receive-buffer space can make the peer writable.
        if let Some(peer) = peer {
            wake_unix_socket_poll_waiters(&peer);
        }

        let mut copied = 0usize;
        for segment in buf.segments_mut() {
            let copy_len = segment.len().min(packet.len().saturating_sub(copied));
            if copy_len == 0 {
                break;
            }
            segment[..copy_len].copy_from_slice(&packet[copied..copied + copy_len]);
            copied += copy_len;
        }
        if copied < packet.len() {
            let mut inner = self.inner.lock();
            if inner.socket_type == UnixSocketType::Stream {
                let remaining = packet[copied..].to_vec();
                inner.recv_bytes += remaining.len();
                inner.recv_queue.push_front(remaining);
            }
        }
        Ok(copied)
    }

    fn write(&self, buf: UserBuffer, flags: OpenFlags) -> Result<usize, Errno> {
        let nonblock = flags.contains(OpenFlags::NONBLOCK);
        let payload_len = buf.len();
        if payload_len == 0 {
            return Ok(0);
        }

        let peer = {
            let inner = self.inner.lock();
            inner.peer.as_ref().and_then(Weak::upgrade)
        };
        let Some(peer) = peer else {
            return Err(Errno::EPIPE);
        };

        let write_len = loop {
            let peer_inner = peer.lock();
            let available = UNIX_SOCKET_RECV_LIMIT.saturating_sub(peer_inner.recv_bytes);
            if available > 0 {
                break payload_len.min(available);
            }
            drop(peer_inner);

            if check_pending_signal() {
                return Err(Errno::EINTR);
            }
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            suspend_current_and_run_next();
        };

        let mut payload = vec![0u8; write_len];
        let mut payload_len = 0usize;
        for segment in buf.segments() {
            let copy_len = segment.len().min(write_len - payload_len);
            let end = payload_len + copy_len;
            payload[payload_len..end].copy_from_slice(&segment[..copy_len]);
            payload_len = end;
            if payload_len == write_len {
                break;
            }
        }

        if payload_len == 0 {
            return Ok(0);
        }

        let attached_prog = {
            let mut peer_inner = peer.lock();
            let filter = peer_inner.attached_prog.clone();
            match peer_inner.socket_type {
                UnixSocketType::Datagram | UnixSocketType::Stream => {
                    peer_inner.recv_bytes += payload_len;
                    peer_inner.recv_queue.push_back(payload);
                }
            }
            filter
        };

        // New data makes the peer readable.  Do this after releasing the
        // socket lock so a woken epoll waiter can recheck readiness directly.
        wake_unix_socket_poll_waiters(&peer);

        if let Some(filter) = attached_prog {
            let _ = filter.run();
        }
        Ok(payload_len)
    }

    fn poll(&self, interests: PollEvents) -> PollEvents {
        let (readable, peer) = {
            let inner = self.inner.lock();
            (
                !inner.recv_queue.is_empty(),
                inner.peer.as_ref().and_then(Weak::upgrade),
            )
        };
        let Some(peer) = peer else {
            return interests.ready(true, true) | PollEvents::HUP;
        };
        let writable =
            interests.contains(PollEvents::OUT) && peer.lock().recv_bytes < UNIX_SOCKET_RECV_LIMIT;
        interests.ready(readable, writable)
    }

    fn poll_wait_queues(&self, _interests: PollEvents) -> Vec<PollQueue> {
        alloc::vec![self.inner.lock().poll_waiters.clone()]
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
