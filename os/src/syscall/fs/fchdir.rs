use super::*;

pub fn sys_fchdir(fd: usize) -> isize {
    let file = {
        let files = current_files();
        let inner = files.exclusive_access();
        if fd >= inner.fds.len() {
            return EBADF.as_isize();
        }
        let Some(file) = inner.fds[fd].file.as_ref() else {
            return EBADF.as_isize();
        };
        file.clone()
    };

    let Some(dentry) = file.get_dentry() else {
        return ENOTDIR.as_isize();
    };
    if dentry.inode.get_stat().mode & S_IFMT != 0o040000 {
        return ENOTDIR.as_isize();
    }

    let task = current_task().unwrap();
    let fs = task.inner_exclusive_access().fs.clone();
    fs.exclusive_access().set_pwd(dentry);
    0
}
