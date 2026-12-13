use super::*;

pub fn sys_renameat2(
    _olddirfd: i32,
    oldpath_ptr: usize,
    _newdirfd: i32,
    newpath_ptr: usize,
    flags: usize,
) -> isize {
    const RENAME_NOREPLACE: usize = 1;
    if flags & !RENAME_NOREPLACE != 0 {
        return EINVAL.as_isize();
    }

    let task = current_task().unwrap();
    let mm = current_user_mm();

    let old_path = normalize_leading_dot_path(
        if let Ok(s) = read_user_string(&mm, oldpath_ptr as *const u8, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        },
    );
    let new_path = normalize_leading_dot_path(
        if let Ok(s) = read_user_string(&mm, newpath_ptr as *const u8, USER_STRING_MAX_LEN) {
            s
        } else {
            return EFAULT.as_isize();
        },
    );

    // 解析父目录和文件名
    let old_parent_path = parent_path(&old_path);
    let old_name = file_name(&old_path);
    let new_parent_path = parent_path(&new_path);
    let new_name = file_name(&new_path);

    let fs = task.inner_exclusive_access().fs.clone();
    let cwd = fs.exclusive_access().get_pwd();

    // 找到新老父目录的内存 Dentry
    if let (Ok(old_parent), Ok(new_parent)) = (
        cwd.find_tree(&old_parent_path, true),
        cwd.find_tree(&new_parent_path, true),
    ) {
        // 判断是否在同一个目录下操作（如同目录内重命名 mv /a/foo /a/bar）
        let same_dir = Arc::ptr_eq(&old_parent, &new_parent);

        let rename_locked = || -> isize {
            if same_dir {
                let mounted = old_parent.mounted_children.lock();
                if mounted.contains_key(&old_name) || mounted.contains_key(&new_name) {
                    return EBUSY.as_isize();
                }
            } else if old_parent.mounted_children.lock().contains_key(&old_name)
                || new_parent.mounted_children.lock().contains_key(&new_name)
            {
                return EBUSY.as_isize();
            }

            // Materialize an uncached source without publishing any namespace change yet.
            let moved_dentry = old_parent
                .children
                .lock()
                .get(&old_name)
                .cloned()
                .or_else(|| {
                    old_parent.inode.find(&old_name).map(|inode| {
                        crate::fs::Dentry::new(old_name.clone(), inode, Arc::downgrade(&old_parent))
                    })
                });
            let Some(moved_dentry) = moved_dentry else {
                return ENOENT.as_isize();
            };

            if (moved_dentry.inode.get_stat().mode & 0o170000) == 0o040000 && !same_dir {
                let mut ancestor = Some(new_parent.clone());
                while let Some(node) = ancestor {
                    if Arc::ptr_eq(&node, &moved_dentry) {
                        return EINVAL.as_isize();
                    }
                    ancestor = node.parent().upgrade();
                }
            }

            let disk_result = old_parent.inode.rename_dir_entry(
                &old_name,
                &new_parent.inode,
                &new_name,
                flags & RENAME_NOREPLACE != 0,
            );
            if let Err(error) = disk_result {
                return match error {
                    RenameError::NotFound => ENOENT.as_isize(),
                    RenameError::Exists => EEXIST.as_isize(),
                    RenameError::NotDir => ENOTDIR.as_isize(),
                    RenameError::IsDir => EISDIR.as_isize(),
                    RenameError::NotEmpty => ENOTEMPTY.as_isize(),
                    RenameError::CrossDevice => EXDEV.as_isize(),
                    RenameError::Invalid => EINVAL.as_isize(),
                    RenameError::Io => EIO.as_isize(),
                };
            }

            // Commit the cache update only after the filesystem operation succeeded.
            if same_dir {
                // Readers check `children` before `negative_children`. Clear
                // negatives before publishing the renamed entry, otherwise a
                // lockless reader can observe old-negative/new-positive in
                // the opposite order and report a transient false ENOENT.
                old_parent.invalidate_negative_child_locked(&old_name);
                old_parent.invalidate_negative_child_locked(&new_name);
                let mut children = old_parent.children.lock();
                let moved_dentry = children.remove(&old_name).unwrap_or(moved_dentry);
                if let Some(replaced_dentry) = children.remove(&new_name) {
                    replaced_dentry.mark_unlinked();
                }
                moved_dentry.relocate(new_name.clone(), Arc::downgrade(&new_parent));
                children.insert(new_name.clone(), moved_dentry);
            } else {
                old_parent.invalidate_negative_child_locked(&old_name);
                new_parent.invalidate_negative_child_locked(&new_name);
                let moved_dentry = old_parent
                    .children
                    .lock()
                    .remove(&old_name)
                    .unwrap_or(moved_dentry);
                if let Some(replaced_dentry) = new_parent.children.lock().remove(&new_name) {
                    replaced_dentry.mark_unlinked();
                }
                moved_dentry.relocate(new_name.clone(), Arc::downgrade(&new_parent));
                new_parent
                    .children
                    .lock()
                    .insert(new_name.clone(), moved_dentry);
            }
            0
        };

        if same_dir {
            let _guard = old_parent.namespace_lock.lock();
            return rename_locked();
        }

        let old_addr = Arc::as_ptr(&old_parent) as usize;
        let new_addr = Arc::as_ptr(&new_parent) as usize;
        if old_addr < new_addr {
            let _old_guard = old_parent.namespace_lock.lock();
            let _new_guard = new_parent.namespace_lock.lock();
            return rename_locked();
        } else {
            let _new_guard = new_parent.namespace_lock.lock();
            let _old_guard = old_parent.namespace_lock.lock();
            return rename_locked();
        }
    }

    ENOENT.as_isize()
}
