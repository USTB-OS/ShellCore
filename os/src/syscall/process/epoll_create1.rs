use super::*;

// ID 20: sys_epoll_create1
pub fn sys_epoll_create1(_flags: i32) -> isize {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let mut files = files.exclusive_access();
    let Some(fd) = files.alloc_fd(task.nofile_limit()) else {
        return EMFILE.as_isize();
    };
    files.set_fd(
        fd,
        Arc::new(EpollFile::new()),
        FdFlags::from_bits_truncate(_flags as usize),
        OpenFlags::RDWR.bits() as usize,
    );
    fd as isize
}
