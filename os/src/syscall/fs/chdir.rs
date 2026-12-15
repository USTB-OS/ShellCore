use super::*;

pub fn sys_chdir(path: *const u8) -> isize {
    let mm = current_user_mm();
    let path_str = read_user_string(&mm, path, USER_STRING_MAX_LEN);

    let path_str = if let Ok(path_str) = path_str {
        if path_str.len() > 255 {
            return ENAMETOOLONG.as_isize();
        }
        normalize_leading_dot_path(path_str)
    } else {
        return EFAULT.as_isize();
    };

    debug!(
        "kernel:pid[{}] sys_chdir: path={}",
        current_task().unwrap().getpid(),
        path_str
    );

    let task = current_task().unwrap();
    let fs = task.inner_exclusive_access().fs.clone();
    let cwd = fs.exclusive_access().get_pwd();
    let current_path = cwd.get_full_path();

    let full_path = if path_str.starts_with('/') {
        path_str // 绝对路径
    } else {
        // 相对路径，拼接 CWD
        let mut p = current_path;
        if !p.ends_with('/') {
            p.push('/');
        }
        p.push_str(&path_str);
        p
    };

    let inode = match open_file(cwd, full_path.as_str(), OpenFlags::DIRECTORY, 0) {
        Ok(inode) => inode,
        Err(err) => return err.as_isize(),
    };
    fs.exclusive_access().set_pwd(inode.get_dentry());
    0
}
