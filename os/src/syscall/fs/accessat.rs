use super::*;

pub fn sys_accessat(dirfd: isize, path: *const u8, mode: u32, _flags: u32) -> isize {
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

    let entry = match lookup_at(dirfd, &path_str, _flags & 0x100 == 0) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if mode == 0 {
        return 0;
    }
    let stat = entry.inode.get_stat();
    let file_mode = stat.mode & 0o777;
    if (mode & 4) != 0 && (file_mode & 0o444) == 0 {
        return EACCES.as_isize();
    }

    if (mode & 2) != 0 && (file_mode & 0o222) == 0 {
        return EACCES.as_isize();
    }
    if (mode & 1) != 0 && (file_mode & 0o111) == 0 {
        return EACCES.as_isize();
    }
    0
}
