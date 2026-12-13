use super::*;

// ID 19: sys_eventfd2
pub fn sys_eventfd2(initval: u32, _flags: i32) -> isize {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let mut files = files.exclusive_access();
    let Some(fd) = files.alloc_fd(task.nofile_limit()) else {
        return EMFILE.as_isize();
    };
    files.set_fd(
        fd,
        Arc::new(EventFile::new(initval)),
        FdFlags::from_bits_truncate(_flags as usize),
        0,
    );
    fd as isize
}
