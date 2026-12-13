use super::*;

/// 读出符号链接内容（文件本体而非目标）到用户缓冲区，返回实际读出的字节数
pub fn sys_readlinkat(_dirfd: isize, _path: *const u8, _buf: *mut u8, _len: usize) -> isize {
    // 合法性检查
    if _path.is_null() {
        return EFAULT.as_isize();
    }
    if _len == 0 {
        return 0;
    }
    if _buf.is_null() {
        return EFAULT.as_isize();
    }
    // 路径获取
    let mm = current_user_mm();
    let path_str = match try_translated_str_with_limit(&mm, _path, PATH_MAX_LEN) {
        Ok(path) => path,
        Err(UserCStringError::TooLong) => return ENAMETOOLONG.as_isize(),
        Err(UserCStringError::Invalid) => return EFAULT.as_isize(),
    };
    if path_str.is_empty() {
        return ENOENT.as_isize();
    }
    if path_str.len() > PATH_MAX_LEN || path_str.split('/').any(|part| part.len() > NAME_MAX_LEN) {
        return ENAMETOOLONG.as_isize();
    }
    // 获取工作路径并查找
    let base_dentry = if path_str.starts_with('/') {
        ROOT_DENTRY.clone()
    } else if _dirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if _dirfd < 0 || _dirfd as usize >= inner.fds.len() {
            return EBADF.as_isize();
        }
        let dentry = match &inner.fds[_dirfd as usize].file {
            Some(file) => file.get_dentry(),
            None => return EBADF.as_isize(),
        };
        drop(inner);
        match dentry {
            Some(dentry) if (dentry.inode.get_stat().mode & S_IFMT) == 0o040000 => dentry,
            Some(_) | None => return ENOTDIR.as_isize(),
        }
    };
    // 查找路径对应的 dentry
    let link_dentry = match base_dentry.find_tree(&path_str, false) {
        Ok(d) => d,
        Err(0) => return ELOOP.as_isize(),
        Err(1) => return ENOTDIR.as_isize(),
        Err(_) => return ENOENT.as_isize(),
    };
    // 文件类型检查
    let st = link_dentry.inode.get_stat();
    let is_symlink = (st.mode & 0o170000) == 0o120000; // 符号链接
    if !is_symlink {
        return EINVAL.as_isize();
    }
    // Read directly into the pinned userspace segments.  A readlink caller may
    // provide a buffer much shorter than the link target, so allocating and
    // reading the complete target here only adds copy and heap traffic.
    let Ok(link_len) = usize::try_from(st.size) else {
        return EIO.as_isize();
    };
    let copy_len = core::cmp::min(link_len, _len);
    if copy_len == 0 {
        return 0;
    }
    let Some(mut user_buf) = crate::mm::translated_user_buffer_mut(&mm, _buf, copy_len) else {
        return EFAULT.as_isize();
    };
    let mut copied = 0usize;
    for seg in user_buf.buffers.iter_mut() {
        if copied >= copy_len {
            break;
        }
        let take = core::cmp::min(seg.len(), copy_len - copied);
        let read_len = link_dentry.inode.read_at(copied, &mut seg[..take]);
        copied += read_len;
        if read_len != take {
            break;
        }
    }
    copied as isize
}
