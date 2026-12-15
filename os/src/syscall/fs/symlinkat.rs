use super::*;

pub fn sys_symlinkat(target: *const u8, newdirfd: isize, linkpath: *const u8) -> isize {
    let mm = current_user_mm();
    let task = current_task().unwrap();

    let target_str = match read_path(&mm, target) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    let linkpath_str = match read_path(&mm, linkpath) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if linkpath_str.is_empty() || target_str.is_empty() {
        return ENOENT.as_isize();
    }
    debug!(
        "kernel:pid[{}] sys_symlinkat: target={}, linkpath={}",
        task.getpid(),
        target_str,
        linkpath_str
    );

    match lookup_at(newdirfd, &linkpath_str, false) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    let (parent_dentry, name) = match parent_at(newdirfd, &linkpath_str) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if linkpath_str.ends_with('/') {
        return ENOENT.as_isize();
    }
    parent_dentry
        .symlink_child(name, &target_str)
        .map_or_else(|e| e.as_isize(), |_| 0)
}
