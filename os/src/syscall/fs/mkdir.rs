use super::*;

pub fn sys_mkdir(path: *const u8, _mode: u32) -> isize {
    let mm = current_user_mm();

    let path = translate_path(&mm, path);
    let path = if let Ok(path) = path {
        if path.is_empty() {
            return EINVAL.as_isize(); // 无效路径
        }
        normalize_leading_dot_path(path)
    } else {
        return path.err().unwrap().as_isize();
    };

    debug!(
        "kernel:pid[{}] sys_mkdir: path={}",
        current_task().unwrap().getpid(),
        path
    );

    let start = if path.starts_with('/') {
        ROOT_DENTRY.clone()
    } else {
        current_pwd()
    };

    // 目标存在
    match start.find_tree(&path, true) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    make_dir(&start, &path, _mode).map_or_else(|err| err.as_isize(), |_| 0)
}
