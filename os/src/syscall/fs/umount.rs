use super::*;

pub fn sys_umount(target: *const u8, flags: u32) -> isize {
    if current_euid() != 0 {
        return EPERM.as_isize();
    }
    if flags != 0 {
        return EINVAL.as_isize();
    }
    let result = read_path(&current_user_mm(), target)
        .and_then(|path| lookup_at(AT_FDCWD, &path, true))
        .and_then(|entry| entry.unmount_basic_volume());
    match result {
        Ok(()) => 0,
        Err(err) => err.as_isize(),
    }
}
