use super::*;

/// 修改权限模式
pub fn sys_fchmodat(dirfd: isize, path_ptr: *const u8, mode: u32) -> isize {
    let mm = current_user_mm();
    let euid = current_euid();

    let path = match read_path(&mm, path_ptr) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    match lookup_at(dirfd, &path, true) {
        Ok(dentry) => {
            let mut perm = dentry.inode.get_stat().permissions();
            // 鉴权：仅root或所有者可以修改
            if euid != 0 && perm.uid != euid {
                return EPERM.as_isize();
            }

            // 仅修改(特殊)权限位
            let new_mode = (perm.mode.bits() & !0o7777) | (mode as u16 & 0o7777);
            perm.set_mode(crate::auth::FileMode::from_bits_truncate(new_mode));

            dentry
                .inode
                .set_perm(perm)
                .map_or_else(|err| err.as_isize(), |_| 0)
        }
        Err(err) => err.as_isize(),
    }
}
