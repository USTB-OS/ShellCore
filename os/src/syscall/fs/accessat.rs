use super::*;

pub fn sys_accessat(dirfd: isize, path: *const u8, mode: u32, _flags: u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let path_str = normalize_leading_dot_path(if let Ok(s) = read_user_string(&mm, path, USER_STRING_MAX_LEN) {
        s
    } else {
        return EFAULT.as_isize();
    });
    info!(
        "kernel:pid[{}] sys_accessat: dirfd={}, path={}, mode={}",
        task.getpid(),
        dirfd,
        path_str,
        mode
    );

    let start_dentry = if path_str.starts_with('/') {
        crate::fs::ROOT_DENTRY.clone()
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
                // 检查 fd 是否指向目录
                if (dentry.inode.get_stat().mode & 0o170000) != 0o040000 {
                    return ENOTDIR.as_isize();
                }
                dentry
            } else {
                return EBADF.as_isize();
            }
        } else {
            return EBADF.as_isize();
        }
    };

    if let Some(os_inode) = open_file(start_dentry, path_str.as_str(), OpenFlags::RDONLY, 0) {
        if mode == 0 {
            return 0;
        }
        let stat = os_inode.inode().get_stat();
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
    } else {
        ENOENT.as_isize() // 文件不存在
    }
}
