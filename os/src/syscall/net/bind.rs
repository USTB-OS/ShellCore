use super::*;

pub fn sys_bind(fd: usize, addr: *const u8, _addr_len: usize) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return Errno::EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner); // 提早释放锁
    if let Some(_netlink_sock) = file.as_any().downcast_ref::<StandardNetlinkSocket>() {
        // 对于简化的 Netlink 实现，不需要真实的端口绑定逻辑，返回成功即可
        return 0;
    }
    //  Raw Socket，防止等会儿 ping 的时候报同样的错
    if let Some(_raw_sock) = file.as_any().downcast_ref::<crate::net::socket::RawSocket>() {
        return 0;
    }
    if let Some(udp_socket) = file.as_any().downcast_ref::<crate::net::socket::UdpSocket>() {
        // 从 addr 中安全读取端口信息
        let mut port = {
            if let Some(p) = try_translated_read(&mm, (addr as usize + 2) as *const u16) {
                u16::from_be(p)
            } else {
                return EFAULT.as_isize();
            }
        };
        if port == 0 {
            port = alloc_ephemeral_port();
        }

        // 绑定端口
        return udp_socket.bind(port);
    }
    if let Some(socket) = file.as_any().downcast_ref::<TcpSocket>() {
        // 1. 从用户态读取 16 字节的 sockaddr_in
        let sockaddr = {
            if let Some(s) = try_translated_read(&mm, addr as *const [u8; 16]) {
                s
            } else {
                return EFAULT.as_isize();
            }
        };
        // 2. 解析大端序的端口号
        let mut port = u16::from_be_bytes([sockaddr[2], sockaddr[3]]);
        if port == 0 {
            port = alloc_ephemeral_port();
        }
       *socket.local_port.lock() = Some(port);
        return 0;
        0
    } else {
        Errno::ENOTSOCK.as_isize()
    }
}
