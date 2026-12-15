use super::*;

pub fn sys_statfs(path: *const u8, buf: *mut Statfs) -> isize {
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    trace!(
        "kernel:pid[{}] sys_statfs path={}",
        current_task().unwrap().getpid(),
        path_str
    );

    if buf.is_null() {
        return EFAULT.as_isize();
    }

    let target_dentry = match lookup_at(AT_FDCWD, &path_str, true) {
        Ok(dentry) => dentry,
        Err(err) => return err.as_isize(),
    };

    // 2. 多态调用
    let stat = target_dentry.inode.statfs();

    // 3. 将真实数据写入用户空间
    if write_user(&mm, buf, stat).is_err() {
        return EFAULT.as_isize();
    }

    0 // Success!
}
