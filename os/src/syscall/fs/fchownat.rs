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
    let path = match read_path(&mm, path_ptr) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    match lookup_at(dirfd, &path, true) {
        Ok(dentry) => {
            let mut perm = dentry.inode.get_stat().permissions();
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

            dentry
                .inode
                .set_perm(perm)
                .map_or_else(|err| err.as_isize(), |_| 0)
        }
        Err(err) => err.as_isize(),
    }
}
