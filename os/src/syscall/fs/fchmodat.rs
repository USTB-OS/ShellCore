use super::*;

/// 修改权限模式
pub fn sys_fchmodat(dirfd: isize, path_ptr: *const u8, mode: u32) -> isize {
    let mm = current_user_mm();
    let euid = current_euid();

    let path = {
        if let Ok(s) = read_user_string(&mm, path_ptr, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };

    let base_dir = if path.starts_with('/') {
        crate::fs::ROOT_DENTRY.clone()
    } else if dirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0
            || (dirfd as usize) >= inner.fds.len()
            || inner.fds[dirfd as usize].file.is_none()
        {
            return EBADF.as_isize();
        }
        // 从 dirfd 对应的目录开始查找
        if let Some(dentry) = inner.fds[dirfd as usize]
            .file
            .as_ref()
            .and_then(|f| f.get_dentry())
        {
            dentry
        } else {
            return EBADF.as_isize();
        }
    };
    match base_dir.find_tree(path.as_str(), true) {
        Ok(dentry) => {
            let mut perm = dentry.inode.get_perm();
            // 鉴权：仅root或所有者可以修改
            if euid != 0 && perm.uid != euid {
                return EPERM.as_isize();
            }

            // 仅修改(特殊)权限位
            let new_mode = (perm.mode.bits() & !0o7777) | (mode as u16 & 0o7777);
            perm.set_mode(crate::auth::FileMode::from_bits_truncate(new_mode));

            if dentry.inode.set_perm(perm) {
                0
            } else {
                EACCES.as_isize()
            }
        }
        Err(1) => ENOTDIR.as_isize(),
        Err(_) => ENOENT.as_isize(),
    }
}
