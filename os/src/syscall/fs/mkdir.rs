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
    if start.find_tree(&path, true).is_ok() {
        return EEXIST.as_isize();
    }

    // 父目录不存在
    let parent = parent_path(&path);
    if start.find_tree(&parent, true).is_err() {
        return ENOENT.as_isize();
    }

    if let Some(_) = make_dir(path.as_str(), _mode) {
        0
    } else {
        EACCES.as_isize() // 权限不足
    }
}
