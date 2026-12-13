use super::*;

/// 返回打开文件的stat
pub fn sys_fstatfs(fd: usize, buf: *mut Statfs) -> isize {
    if buf.is_null() {
        return EFAULT.as_isize();
    }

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
        return ENOSYS.as_isize();
    };
    let stat = dentry.inode.statfs();
    let mm = current_user_mm();
    if !try_translated_write(&mm, buf, stat) {
        return EFAULT.as_isize();
    }
    0
}
