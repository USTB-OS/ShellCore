use super::*;

pub fn sys_mkdir(dirfd: isize, path: *const u8, _mode: u32) -> isize {
    let mm = current_user_mm();

    let path = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let start = match path_base(dirfd, &path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    // 目标存在
    match start.find_tree(&path, false) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    make_dir(&start, &path, _mode).map_or_else(|err| err.as_isize(), |_| 0)
}
