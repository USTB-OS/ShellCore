use super::*;

pub fn sys_mknod(dirfd: isize, path: *const u8, mode: u32, _dev: u64) -> isize {
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    match lookup_at(dirfd, &path_str, false) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    if path_str.ends_with('/') {
        return ENOENT.as_isize();
    }
    let (parent_dentry, name) = match parent_at(dirfd, &path_str) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    match mode & S_IFMT {
        crate::fs::S_IFIFO => create_fifo_in_dentry(&parent_dentry, name, mode)
            .map_or_else(|err| err.as_isize(), |_| 0),
        0o100000 => create_file_in_dentry(&parent_dentry, name, mode)
            .map_or_else(|err| err.as_isize(), |_| 0),
        _ => ENOSYS.as_isize(),
    }
}
