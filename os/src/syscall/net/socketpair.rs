use super::*;

pub fn sys_socketpair(domain: usize, socket_type: usize, protocol: usize, sv: *mut u8) -> isize {
    const AF_UNIX: usize = 1;
    const SOCK_STREAM: usize = 1;
    const SOCK_DGRAM: usize = 2;
    const SOCK_SEQPACKET: usize = 5;
    const SOCK_NONBLOCK: usize = 0o4000;
    const SOCK_CLOEXEC: usize = 0o2000000;

    let task = current_task().unwrap();
    let mm = current_user_mm();
    let files = task.inner_exclusive_access().files.clone();
    let mut inner = files.exclusive_access();

    if domain != AF_UNIX {
        return Errno::EAFNOSUPPORT.as_isize();
    }
    if protocol != 0 {
        return Errno::EPROTONOSUPPORT.as_isize();
    }
    let real_type = socket_type & 0xff;
    let socket_kind = match real_type {
        SOCK_STREAM => UnixSocketType::Stream,
        SOCK_DGRAM | SOCK_SEQPACKET => UnixSocketType::Datagram,
        _ => return Errno::EPROTOTYPE.as_isize(),
    };

    let nofile_limit = task.nofile_limit();
    let left_fd = match inner.alloc_fd(nofile_limit) {
        Some(fd) => fd,
        None => return Errno::EMFILE.as_isize(),
    };
    let right_fd = match inner.alloc_fd(nofile_limit) {
        Some(fd) => fd,
        None => {
            inner.clear_fd(left_fd);
            return Errno::EMFILE.as_isize();
        }
    };
    let (left, right) = UnixSocket::pair(socket_kind);
    let status = O_RDWR as usize | if (socket_type & SOCK_NONBLOCK) != 0 { SOCK_NONBLOCK } else { 0 };
    let fd_flags = FdFlags::from_bits_truncate(socket_type);
    inner.set_fd(left_fd, Arc::new(left), fd_flags, status);
    inner.set_fd(right_fd, Arc::new(right), fd_flags, status);
    drop(inner);

    let mut data = [0u8; 8];
    data[..4].copy_from_slice(&(left_fd as i32).to_ne_bytes());
    data[4..].copy_from_slice(&(right_fd as i32).to_ne_bytes());
    if write_user(&mm, sv as *mut [u8; 8], data).is_err() {
        return Errno::EFAULT.as_isize();
    }
    0
}
