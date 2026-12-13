use super::*;

pub fn sys_fstatat(dirfd: isize, path_ptr: *const u8, st: *mut Stat, flags: usize) -> isize {
    let mm = current_user_mm();
    let path_str = {
        if let Ok(s) = crate::mm::read_user_string(&mm, path_ptr, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    const AT_SYMLINK_NOFOLLOW: usize = 0x100;
    const AT_EMPTY_PATH: usize = 0x1000;
    let follow_links = (flags & AT_SYMLINK_NOFOLLOW) == 0;

    let cwd = current_pwd();
    //空路径查找文件描述符
    if path_str.is_empty() {
        if (flags & AT_EMPTY_PATH) == 0 {
            return ENOENT.as_isize();
        }
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0 || (dirfd as usize) >= inner.fds.len() {
            return EBADF.as_isize();
        }
        let Some(file) = &inner.fds[dirfd as usize].file else {
            return EBADF.as_isize();
        };
        let file = file.clone();
        drop(inner);
        let mut stat = file.get_stat();
        if let Some(&(asec, ansec, msec, mnsec)) = TIME_CACHE.lock().get(&stat.ino) {
            stat.atime_sec = asec;
            stat.atime_nsec = ansec;
            stat.mtime_sec = msec;
            stat.mtime_nsec = mnsec;
        }
        if write_user(&mm, st, stat).is_err() {
            return EFAULT.as_isize();
        }
        return 0;
    }

    if path_str.contains("Zone.Identifier") {
        let mut stat: Stat = unsafe { core::mem::zeroed() };
        stat.mode = 0o100755; // 假装它是个普通空文件，让 du 闭嘴
        stat.size = 0;
        if write_user(&mm, st, stat).is_err() { return EFAULT.as_isize() }
        return 0;
    }
    let base_dir = if path_str.starts_with('/') {
        ROOT_DENTRY.clone()
    } else if dirfd == AT_FDCWD {
        cwd.clone()
    } else {
        // 相对路径 + 指定的目录 fd
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0
            || (dirfd as usize) >= inner.fds.len()
            || inner.fds[dirfd as usize].file.is_none()
        {
            return EBADF.as_isize();
        }
        let file = inner.fds[dirfd as usize].file.as_ref().unwrap().clone();
        drop(inner);
        if let Some(dentry) = file.get_dentry() {
            if (dentry.inode.get_stat().mode & 0o170000) != 0o040000 {
                return ENOTDIR.as_isize();
            }
            dentry
        } else {
            return ENOTDIR.as_isize();
        }
    };

    // 查找文件（follow_links: stat 跟随符号链接，lstat 不跟随）
    let target_dentry = base_dir.find_tree(&path_str, follow_links);

    match target_dentry {
        Ok(dentry) => {
            let stat = dentry.inode.get_stat();
            //warn!("mtime = {}.{} , atime = {}.{}, inode={}", stat.mtime_sec, stat.mtime_nsec, stat.atime_sec, stat.atime_nsec, dentry.name);
            if write_user(&mm, st, stat).is_err() {
                return EFAULT.as_isize();
            }
            0
        }
        Err(0) => {
            // 符号链接循环
            ELOOP.as_isize()
        }
        Err(1) => {
            // 中间路径不是目录
            ENOTDIR.as_isize()
        }
        Err(_) => {
            // 路径不存在
            ENOENT.as_isize()
        }
    }
}
