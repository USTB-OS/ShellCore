use super::*;

/// 修改所有者/组
pub fn sys_fchownat(dirfd: isize, path_ptr: *const u8, owner: u32, group: u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let euid = current_euid();
    info!(
        "pid[{}] sys_fchownat: dirfd={}, owner={}, group={}",
        task.getpid(),
        dirfd,
        owner,
        group
    );
    let path = {
        if let Ok(s) = read_user_string(&mm, path_ptr, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    info!("pid[{}] sys_fchownat: path '{}'", task.getpid(), path);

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
            // owner/group 参数为 0xffffffff 表示不修改对应项
            let req_owner = if owner == 0xffffffff {
                None
            } else {
                Some(owner)
            };
            let req_group = if group == 0xffffffff {
                None
            } else {
                Some(group)
            };

            // 鉴权
            if euid != 0 {
                // root跳过鉴权
                // 检查是否是所有者
                if let Some(o) = req_owner {
                    if o != perm.uid {
                        return crate::syscall::errno::Errno::EPERM.as_isize();
                    }
                }
                if req_group.is_some() && perm.uid != euid {
                    return EPERM.as_isize();
                }
            }

            if let Some(o) = req_owner {
                perm.set_uid(o);
            }
            if let Some(g) = req_group {
                perm.set_gid(g);
            }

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
