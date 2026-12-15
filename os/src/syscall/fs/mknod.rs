use super::*;

pub fn sys_mknod(dirfd: isize, path: *const u8, mode: u32, _dev: u64) -> isize {
    let mm = current_user_mm();
    let path_str = normalize_leading_dot_path(if let Ok(s) = read_user_string(&mm, path, USER_STRING_MAX_LEN) {
        s
    } else {
        return EFAULT.as_isize();
    });

    if path_str.is_empty() {
        return EINVAL.as_isize();
    }

    let start_dentry = if path_str.starts_with('/') {
        ROOT_DENTRY.clone()
    } else if dirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0 || dirfd as usize >= inner.fds.len() {
            return EBADF.as_isize();
        }
        if let Some(file) = &inner.fds[dirfd as usize].file {
            if let Some(dentry) = file.get_dentry() {
                if (dentry.inode.get_stat().mode & S_IFMT) != 0o040000 {
                    return ENOTDIR.as_isize();
                }
                dentry
            } else {
                return ENOTDIR.as_isize();
            }
        } else {
            return EBADF.as_isize();
        }
    };

    match start_dentry.find_tree(&path_str, true) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    let parent = parent_path(&path_str);
    let parent_dentry = match start_dentry.find_tree(&parent, true) {
        Ok(parent) => parent,
        Err(err) => return err.as_isize(),
    };
    if (parent_dentry.inode.get_stat().mode & S_IFMT) != 0o040000 {
        return ENOTDIR.as_isize();
    }

    match mode & S_IFMT {
        crate::fs::S_IFIFO => {
            let name = file_name(&path_str);
            create_fifo_in_dentry(&parent_dentry, name, mode).map_or_else(|err| err.as_isize(), |_| 0)
        }
        0o100000 => {
            let name = file_name(&path_str);
            create_file_in_dentry(&parent_dentry, name, mode).map_or_else(|err| err.as_isize(), |_| 0)
        }
        _ => ENOSYS.as_isize(),
    }
}
