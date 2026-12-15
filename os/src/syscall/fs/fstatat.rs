use super::*;

pub fn sys_fstatat(dirfd: isize, path_ptr: *const u8, st: *mut Stat, flags: usize) -> isize {
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path_ptr) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    const AT_SYMLINK_NOFOLLOW: usize = 0x100;
    const AT_EMPTY_PATH: usize = 0x1000;
    let follow_links = (flags & AT_SYMLINK_NOFOLLOW) == 0;

    //空路径查找文件描述符
    if path_str.is_empty() {
        if (flags & AT_EMPTY_PATH) == 0 {
            return ENOENT.as_isize();
        }
        let mut stat = if dirfd as i32 == AT_FDCWD as i32 {
            current_pwd().inode.get_stat()
        } else {
            let files = current_files();
            let file = files
                .exclusive_access()
                .fds
                .get(dirfd as usize)
                .and_then(|entry| entry.file.clone());
            let Some(file) = file else {
                return EBADF.as_isize();
            };
            file.get_stat()
        };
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
        if write_user(&mm, st, stat).is_err() {
            return EFAULT.as_isize();
        }
        return 0;
    }
    match lookup_at(dirfd, &path_str, follow_links) {
        Ok(dentry) => {
            let stat = dentry.inode.get_stat();
            //warn!("mtime = {}.{} , atime = {}.{}, inode={}", stat.mtime_sec, stat.mtime_nsec, stat.atime_sec, stat.atime_nsec, dentry.name);
            if write_user(&mm, st, stat).is_err() {
                return EFAULT.as_isize();
            }
            0
        }
        Err(err) => err.as_isize(),
    }
}
