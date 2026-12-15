use super::*;

pub fn sys_ftruncate(fd: usize, len: usize) -> isize {
    if (len as isize) < 0 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let file = {
        let inner = files.exclusive_access();
        let Some(file) = inner.fds.get(fd).and_then(|entry| entry.file.clone()) else {
            return EBADF.as_isize();
        };
        file
    };
    if !file.writable() {
        return EBADF.as_isize();
    }
    let Some(dentry) = file.get_dentry() else {
        return EINVAL.as_isize();
    };
    dentry
        .inode
        .truncate(len)
        .map_or_else(|err| err.as_isize(), |_| 0)
}
