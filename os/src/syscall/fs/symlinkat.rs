use super::*;

pub fn sys_symlinkat(target: *const u8, newdirfd: isize, linkpath: *const u8) -> isize {
    let mm = current_user_mm();
    let task = current_task().unwrap();

    let target_str = {
        if let Ok(s) = read_user_string(&mm, target, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        }
    };
    let linkpath_str =
        normalize_leading_dot_path(if let Ok(s) = read_user_string(&mm, linkpath, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        });
    if linkpath_str.is_empty() || target_str.is_empty() {
        return ENOENT.as_isize();
    }
    debug!(
        "kernel:pid[{}] sys_symlinkat: target={}, linkpath={}",
        task.getpid(),
        target_str,
        linkpath_str
    );

    // 解析起始目录
    let start_dentry = if linkpath_str.starts_with('/') {
        ROOT_DENTRY.clone()
    } else if newdirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if newdirfd < 0 || newdirfd as usize >= inner.fds.len() {
            return EBADF.as_isize();
        }
        if let Some(file) = &inner.fds[newdirfd as usize].file {
            if let Some(dentry) = file.get_dentry() {
                dentry
            } else {
                return EBADF.as_isize();
            }
        } else {
            return EBADF.as_isize();
        }
    };

    // 检查目标是否已存在
    match start_dentry.find_tree(&linkpath_str, false) {
        Ok(_) => return EEXIST.as_isize(),
        Err(ENOENT) => {}
        Err(err) => return err.as_isize(),
    }

    // 解析父目录和文件名
    let parent_path_str = parent_path(&linkpath_str);
    let name = file_name(&linkpath_str);

    let parent_dentry = match start_dentry.find_tree(&parent_path_str, true) {
        Ok(d) => d,
        Err(err) => return err.as_isize(),
    };

    let _namespace_guard = parent_dentry.namespace_lock.lock();
    if parent_dentry.mounted_children.lock().contains_key(&name)
        || parent_dentry.children.lock().contains_key(&name)
    {
        return EEXIST.as_isize();
    }
    // 通过父目录的 inode 创建符号链接
    //warn!("parent_path_str={}, name={}, target_str={}", parent_dentry.inode.type_name(), name, target_str);
    let symlink_inode = match parent_dentry.inode.create_symlink(&name, &target_str) {
        Ok(inode) => inode,
        Err(err) => return err.as_isize(),
    };
    // Match the lockless lookup order: remove a prior miss before making
    // the new positive dentry visible.
    parent_dentry.invalidate_negative_child_locked(&name);
    // 将新创建的 Inode 挂到 VFS 树
    let mut children = parent_dentry.children.lock();
    let new_dentry = Dentry::new(name.clone(), symlink_inode, Arc::downgrade(&parent_dentry));
    children.insert(name, new_dentry);
    0
}
