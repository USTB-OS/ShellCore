use super::*;

pub fn sys_statx(dirfd: isize, path: *const u8, flags: u32, mask: u32, st: *mut Statx) -> isize {
    const AT_SYMLINK_NOFOLLOW: u32 = 0x100;
    const AT_NO_AUTOMOUNT: u32 = 0x800;
    const AT_EMPTY_PATH: u32 = 0x1000;
    const AT_STATX_FORCE_SYNC: u32 = 0x2000;
    const AT_STATX_DONT_SYNC: u32 = 0x4000;
    const AT_STATX_SYNC_TYPE: u32 = AT_STATX_FORCE_SYNC | AT_STATX_DONT_SYNC; // 0x6000
    const AT_ALLOWED_FLAGS: u32 =
        AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT | AT_EMPTY_PATH | AT_STATX_SYNC_TYPE;
    const STATX_RESERVED: u32 = 0x8000_0000;

    // 1. 拷贝路径，允许空路径
    let mm = current_user_mm();
    let path_str = if path.is_null() && (flags & AT_EMPTY_PATH) != 0 {
        String::new()
    } else {
        match read_path(&mm, path) {
            Ok(path) => path,
            Err(err) => return err.as_isize(),
        }
    };
    //println!("kernel:pid[{}] sys_statx: dirfd={}, path={}, flags=0x{:x}, mask=0x{:x}", task.process().pid.0, dirfd, path_str, flags, mask);

    // 2. do_statx：mask 的保留位（bit31, STATX__RESERVED）置位 → EINVAL
    if (mask & STATX_RESERVED) != 0 {
        return EINVAL.as_isize();
    }
    // 3. do_statx：AT_STATX_SYNC_TYPE 三个位全部置 1 是保留值 → EINVAL
    if (flags & AT_STATX_SYNC_TYPE) == AT_STATX_SYNC_TYPE {
        return EINVAL.as_isize();
    }
    // 4. vfs_statx：未知标志位 → EINVAL
    if (flags & !AT_ALLOWED_FLAGS) != 0 {
        return EINVAL.as_isize();
    }

    if path_str.is_empty() {
        // 空路径：不带 AT_EMPTY_PATH 时内核返回 ENOENT（不是 EINVAL）
        if (flags & AT_EMPTY_PATH) == 0 {
            return ENOENT.as_isize();
        }

        let mut statx_data = if dirfd as i32 == AT_FDCWD as i32 {
            current_pwd().inode.get_statx()
        } else {
            let files = current_files();
            let inner = files.exclusive_access();
            if dirfd < 0 || dirfd as usize >= inner.fds.len() {
                return EBADF.as_isize();
            }

            let Some(file) = inner.fds[dirfd as usize].file.as_ref() else {
                return EBADF.as_isize();
            };
            let file = file.clone();
            drop(inner);
            if let Some(dentry) = file.get_dentry() {
                dentry.inode.get_statx()
            } else {
                crate::fs::stat_to_statx(file.get_stat())
            }
        };
        // 检查是否有缓存的时间数据，如果有则覆盖 stat 中的时间字段
        if let Some(&(asec, ansec, msec, mnsec)) = TIME_CACHE.lock().get(&statx_data.stx_ino) {
            statx_data.stx_atime.tv_sec = asec;
            statx_data.stx_atime.tv_nsec = ansec as u32;
            statx_data.stx_mtime.tv_sec = msec;
            statx_data.stx_mtime.tv_nsec = mnsec as u32;
        }
        if write_user(&mm, st, statx_data).is_err() {
            return EFAULT.as_isize();
        }
        return 0;
    }

    let follow_links = (flags & AT_SYMLINK_NOFOLLOW) == 0;
    match lookup_at(dirfd, &path_str, follow_links) {
        Ok(target_dentry) => {
            let mut stat = target_dentry.inode.get_statx();
            // 检查是否有缓存的时间数据，如果有则覆盖 stat 中的时间字段
            if let Some(&(asec, ansec, msec, mnsec)) = TIME_CACHE.lock().get(&stat.stx_ino) {
                stat.stx_atime.tv_sec = asec;
                stat.stx_atime.tv_nsec = ansec as u32;
                stat.stx_mtime.tv_sec = msec;
                stat.stx_mtime.tv_nsec = mnsec as u32;
            }

            if write_user(&mm, st, stat).is_err() {
                return EFAULT.as_isize();
            }
            0
        }
        // find_tree 错误码：0=ELOOP(符号链接循环), 1=ENOTDIR(中间分量非目录), 2=ENOENT(不存在)
        Err(err) => err.as_isize(),
    }
}
