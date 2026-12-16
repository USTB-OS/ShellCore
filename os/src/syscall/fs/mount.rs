use super::*;

pub fn sys_mount(
    source: *const u8,
    target: *const u8,
    filesystemtype: *const u8,
    mountflags: u32,
) -> isize {
    if current_euid() != 0 {
        return EPERM.as_isize();
    }
    let mm = current_user_mm();
    let mount = || {
        let source = read_path(&mm, source)?;
        let target = read_path(&mm, target)?;
        let fs = read_path(&mm, filesystemtype)?;
        if source != "/dev/vda2" || fs != "vfat" || mountflags != 0 {
            return Err(ENOSYS);
        }
        lookup_at(AT_FDCWD, &target, true)?.mount_basic_volume()
    };
    match mount() {
        Ok(()) => 0,
        Err(err) => err.as_isize(),
    }
}
