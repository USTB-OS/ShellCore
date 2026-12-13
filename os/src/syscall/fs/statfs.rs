use super::*;

pub fn sys_statfs(path: *const u8, buf: *mut Statfs) -> isize {
    let mm = current_user_mm();
    let path_str = match try_translated_str_with_limit(&mm, path, PATH_MAX_LEN) {
        Ok(path) => path,
        Err(UserCStringError::TooLong) => return ENAMETOOLONG.as_isize(),
        Err(UserCStringError::Invalid) => return EFAULT.as_isize(),
    };
    trace!(
        "kernel:pid[{}] sys_statfs path={}",
        current_task().unwrap().getpid(),
        path_str
    );

    if buf.is_null() {
        return EFAULT.as_isize();
    }

    // 1. 根据传入的路径，从目录树中找到对应的文件/目录节点
    let start_dentry = if path_str.starts_with('/') {
        crate::fs::ROOT_DENTRY.clone()
    } else {
        current_pwd()
    };
    let target_dentry = if path_str == "/" {
        crate::fs::ROOT_DENTRY.clone()
    } else if let Ok(dentry) = start_dentry.find_tree(&path_str, true) {
        dentry
    } else {
        return ENOENT.as_isize(); // 路径不存在，拒绝伪造！
    };

    // 2. 多态调用
    let stat = target_dentry.inode.statfs();

    // 3. 将真实数据写入用户空间
    if !try_translated_write(&mm, buf, stat) {
        return EFAULT.as_isize();
    }

    0 // Success!
}
