use super::*;

/// 调整文件大小
pub fn sys_ftruncate(fd: usize, len: usize) -> isize {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    // 校验
    if fd >= inner.fds.len() {
        return EBADF.as_isize(); // -EBADF (Bad file descriptor)
    }

    // 获取文件
    if let Some(file) = &inner.fds[fd].file {
        let typ = file.get_stat();
        // 打印具体文件结构体类型
        let file_type_name: &str = {
            let a = file.as_any();
            if a.downcast_ref::<OSInode>().is_some() {
                "OSInode"
            } else if a.downcast_ref::<Stdin>().is_some() {
                "Stdin"
            } else if a.downcast_ref::<Stdout>().is_some() {
                "Stdout"
            } else if a.downcast_ref::<Stderr>().is_some() {
                "Stderr"
            } else if a.downcast_ref::<Pipe>().is_some() {
                "Pipe"
            } else if a.downcast_ref::<EpollFile>().is_some() {
                "EpollFile"
            } else if a.downcast_ref::<crate::fs::epoll::EventFile>().is_some() {
                "EventFile"
            } else if a.downcast_ref::<UserPageFaultInfo>().is_some() {
                "UserPageFaultInfo"
            } else if a.downcast_ref::<TcpSocket>().is_some() {
                "TcpSocket"
            } else if a.downcast_ref::<crate::net::socket::UdpSocket>().is_some() {
                "UdpSocket"
            } else if a.downcast_ref::<crate::net::socket::UnixSocket>().is_some() {
                "UnixSocket"
            } else if a
                .downcast_ref::<crate::syscall::bpf::BpfMapFile>()
                .is_some()
            {
                "BpfMapFile"
            } else if a
                .downcast_ref::<crate::syscall::bpf::BpfProgFile>()
                .is_some()
            {
                "BpfProgFile"
            } else {
                "Unknown"
            }
        };
        warn!(
            "[kernel] sys_ftruncate: fd={}, file_type={}, mode=0o{:o}",
            fd, file_type_name, typ.mode
        );
        // 鉴权
        if !file.writable() {
            return EBADF.as_isize();
        }
        // 调用文件系统的 truncate 方法
        if file.truncate(len) {
            return 0;
        } else {
            // 文件系统不支持 truncate（如 pipe、socket 等）
            return EINVAL.as_isize();
        }
    }

    // fd 指定文件不存在
    EBADF.as_isize()
}
