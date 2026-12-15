use super::*;

/// 通过 fd 修改文件所有者和组。
/// Linux: int fchown(int fd, uid_t owner, gid_t group)
/// `0xffffffff` 表示保持对应字段不变。
pub fn sys_fchown(fd: usize, owner: u32, group: u32) -> isize {
    let euid = current_euid();
    let files = current_files();
    let inner = files.exclusive_access();
    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    let Some(dentry) = file.get_dentry() else {
        return EBADF.as_isize();
    };
    let mut perm = dentry.inode.get_stat().permissions();
    let req_owner = (owner != u32::MAX).then_some(owner);
    let req_group = (group != u32::MAX).then_some(group);

    if euid != 0 {
        if let Some(new_owner) = req_owner {
            if perm.uid != euid || new_owner != euid {
                return EPERM.as_isize();
            }
        }
        if req_group.is_some() && perm.uid != euid {
            return EPERM.as_isize();
        }
    }
    if let Some(new_owner) = req_owner {
        perm.set_uid(new_owner);
    }
    if let Some(new_group) = req_group {
        perm.set_gid(new_group);
    }
    dentry
        .inode
        .set_perm(perm)
        .map_or_else(|err| err.as_isize(), |_| 0)
}
