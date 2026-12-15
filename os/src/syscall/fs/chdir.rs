use super::*;

pub fn sys_chdir(path: *const u8) -> isize {
    let mm = current_user_mm();
    let path = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let entry = match lookup_at(AT_FDCWD, &path, true) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if !entry.inode.get_stat().permissions().mode.is_dir() {
        return ENOTDIR.as_isize();
    }
    let fs = current_task().unwrap().inner_exclusive_access().fs.clone();
    fs.exclusive_access().set_pwd(entry);
    0
}
