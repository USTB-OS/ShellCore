use super::*;

pub fn sys_faccessat2(dirfd: isize, path: *const u8, mode: u32, flags: u32) -> isize {
    sys_accessat(dirfd, path, mode, flags)
}
