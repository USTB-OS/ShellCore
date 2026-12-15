use super::*;

pub fn sys_shutdown(fd: usize, how: i32) -> isize {
    let task = crate::task::current_task().unwrap();
    let files = task.files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    if let Some(tcp_wrapper) = file.as_any().downcast_ref::<crate::net::socket::TcpSocket>() {
        if how == 1 || how == 2 {
            tcp_wrapper.disconnect();
            net_poll();
        }
    } else if let Some(_udp_wrapper) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
    } else {
        return ENOTSOCK.as_isize();
    }
    0
}
