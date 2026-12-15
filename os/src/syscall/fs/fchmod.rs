use super::*;

/// 通过 fd 修改文件权限
/// Linux: int fchmod(int fd, mode_t mode)
pub fn sys_fchmod(fd: usize, mode: u32) -> isize {
    let euid = current_euid();
    let files = current_files();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() || inner.fds[fd].file.is_none() {
        return EBADF.as_isize();
    }

    let file = inner.fds[fd].file.as_ref().unwrap().clone();
    drop(inner);

    let dentry = match file.get_dentry() {
        Some(d) => d,
        None => return EBADF.as_isize(),
    };

    let mut perm = dentry.inode.get_stat().permissions();
    // 鉴权：仅root或所有者可以修改
    if euid != 0 && perm.uid != euid {
        return EPERM.as_isize();
    }

    // 仅修改权限位（低12位）
    let new_mode = (perm.mode.bits() & !0o7777) | (mode as u16 & 0o7777);
    perm.set_mode(crate::auth::FileMode::from_bits_truncate(new_mode));

    dentry
        .inode
        .set_perm(perm)
        .map_or_else(|err| err.as_isize(), |_| 0)
}
