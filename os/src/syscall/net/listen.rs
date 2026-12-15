use super::*;

pub fn sys_listen(fd: usize, backlog: i32) -> isize {
    let task = current_task().unwrap();
    let files = task.files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return crate::syscall::errno::Errno::EBADF.as_isize();
    }
    //  提取 file
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);
    // 检查是否是 TCP Socket
    if let Some(socket) = file.as_any().downcast_ref::<crate::net::socket::TcpSocket>() {
        // 暂存的本地端口
        let mut port_lock = socket.local_port.lock();
        let port = if let Some(p) = *port_lock {
            p
        } else {
            // POSIX 标准允许未 bind 直接 listen，此时 OS 需隐式分配端口
            let new_port = alloc_ephemeral_port();
            *port_lock = Some(new_port);
            new_port
        };
        drop(port_lock);
        match socket.listen(port) {
            Ok(()) => {
                socket.is_listener.store(true, Ordering::SeqCst);
                let slot_count = backlog.max(1).min(32) as usize;
                for _ in 1..slot_count {
                    if socket.add_backlog_listener(port).is_err() {
                        break;
                    }
                }
                warn!(
                    "[net/listen] pid={} fd={} local_port={} state=Listen backlog={}",
                    task.getpid(), fd, port, slot_count
                );
                0
            },
            Err(_) => crate::syscall::errno::Errno::EINVAL.as_isize(), // 可能是因为 socket 已经连接或关闭
        }
    }
    // 拦截 UDP Socket
    else if file.as_any().downcast_ref::<crate::net::socket::UdpSocket>().is_some() {
        crate::syscall::errno::Errno::EOPNOTSUPP.as_isize()
    }
    else {
        crate::syscall::errno::Errno::ENOTSOCK.as_isize()
    }
}
