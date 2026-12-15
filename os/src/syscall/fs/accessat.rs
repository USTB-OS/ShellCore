use super::*;

pub fn sys_accessat(dirfd: isize, path: *const u8, mode: u32, flags: u32) -> isize {
    const AT_EACCESS: u32 = 0x200;
    const AT_SYMLINK_NOFOLLOW: u32 = 0x100;
    if mode & !7 != 0 {
        return EINVAL.as_isize();
    }
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    info!(
        "kernel:pid[{}] sys_accessat: dirfd={}, path={}, mode={}",
        task.getpid(),
        dirfd,
        path_str,
        mode
    );

    let entry = match lookup_at(dirfd, &path_str, flags & AT_SYMLINK_NOFOLLOW == 0) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if mode == 0 {
        return 0;
    }
    let stat = entry.inode.get_stat();
    let cred = task.cred();
    let (uid, gid) = {
        let cred = cred.exclusive_access();
        if flags & AT_EACCESS != 0 {
            (cred.euid(), cred.egid())
        } else {
            (cred.uid(), cred.gid())
        }
    };
    let allowed = stat.permissions().permissions_for(uid, gid);
    if (mode & 4 != 0 && !allowed.r)
        || (mode & 2 != 0 && !allowed.w)
        || (mode & 1 != 0 && !allowed.x)
    {
        return EACCES.as_isize();
    }
    0
}
