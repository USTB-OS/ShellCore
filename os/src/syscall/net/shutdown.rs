use super::*;

pub fn sys_shutdown(fd: usize, how: i32) -> isize {
    let task = crate::task::current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    if let Some(tcp_wrapper) = file.as_any().downcast_ref::<crate::net::socket::TcpSocket>() {
        if how == 1 || how == 2 {
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(tcp_wrapper.handle);
            socket.close();
            drop(sockets);
            net_poll();
            let mut sockets = crate::net::SOCKET_SET.exclusive_access();
            let socket = sockets.get_mut::<smoltcp::socket::tcp::Socket>(tcp_wrapper.handle);
            drop(sockets);
        }
    } else if let Some(_udp_wrapper) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
    } else {
        return ENOTSOCK.as_isize();
    }
    0
}
