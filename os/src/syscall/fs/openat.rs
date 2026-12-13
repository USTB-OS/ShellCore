use super::*;

pub fn sys_openat(dirfd: isize, path: *const u8, flags: u32, mode: u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let path_str = normalize_leading_dot_path(if let Ok(s) = read_user_string(&mm, path, USER_STRING_MAX_LEN) {
        s
    } else {
        return EFAULT.as_isize();
    });
    //println!("kernel:pid[{}] tid[{}] sys_openat, dirfd={}, path={}", task.process().pid.0, task.gettid(), dirfd, path_str);
    //debug!("[kernel] sys_openat: dirfd={}, path={}, flags={}", dirfd, path_str, flags);
    const O_TMPFILE: u32 = 0x400000;
    let (readable, writable) = match flags & 0x3 {
        0x0 => (true, false), // O_RDONLY
        0x1 => (false, true), // O_WRONLY
        0x2 => (true, true),  // O_RDWR
        _ => (true, true),
    };

    // 解析起始目录
    let start_dentry = if path_str.starts_with('/') {
        crate::fs::ROOT_DENTRY.clone()
    } else if dirfd == AT_FDCWD {
        current_pwd()
    } else {
        let files = current_files();
        let inner = files.exclusive_access();
        if dirfd < 0 || dirfd as usize >= inner.fds.len() {
            return EBADF.as_isize();
        }
        if let Some(file) = &inner.fds[dirfd as usize].file {
            if let Some(dentry) = file.get_dentry() {
                dentry
            } else {
                return EBADF.as_isize();
            }
        } else {
            return EBADF.as_isize();
        }
    };

    if (flags & O_TMPFILE) != 0 {
        let target_dentry = if let Ok(dentry) = start_dentry.find_tree(&path_str, true) {
            dentry
        } else {
            return ENOENT.as_isize(); // 路径不存在
        };

        let stat = target_dentry.inode.get_stat();
        if (stat.mode & 0o170000) != 0o040000 {
            return ENOTDIR.as_isize(); // 不是目录，报错
        }
        // 3. 将 VfsInode 包装成你的 OSInode / File 结构
        let anon_vfs_inode = Arc::new(TmpfsFileInode::new(0o777));
        let anon_dentry = Dentry::new(
            String::from(""),
            anon_vfs_inode.clone(),
            Arc::downgrade(&target_dentry), // 不挂载到全局树
        );
        let anon_file = Arc::new(OSInode::new(readable, writable, false, anon_dentry));

        let files = current_files();
        let mut inner = files.exclusive_access();
        let fd = match inner.alloc_fd(current_nofile_limit()) {
            Some(fd) => fd,
            None => return EMFILE.as_isize(),
        };

        // 4. 塞入进程的文件描述符表
        inner.set_fd(
            fd,
            anon_file,
            FdFlags::from_bits_truncate(flags as usize),
            flags as usize,
        );
        debug!(
            "kernel:pid[{}] sys_openat: O_TMPFILE success fd={}",
            task.getpid(),
            fd
        );

        return fd as isize;
    }

    let open_flags = OpenFlags::from_bits_truncate(flags);
    let mask = mode & !current_umask();
    if let Some(inode) = open_file(start_dentry, path_str.as_str(), open_flags, mask) {
        let inode_mode = inode.inode().get_stat().mode;
        let inode_type = inode_mode & S_IFMT;
        if open_flags.should_be_directory() && inode_type != 0o040000 {
            trace!(
                "kernel:pid[{}] VFS: sys_openat failed - '{}' is not a directory",
                task.getpid(),
                path_str
            );
            return ENOTDIR.as_isize(); // 目标文件不是目录
        }

        // Shell redirection opens its target with write access and O_TRUNC.
        // Never let that path treat ext4 directory records as regular data.
        if inode_type == 0o040000 && writable {
            return EISDIR.as_isize();
        }

        if inode_type == 0o100000 && writable && open_flags.contains(OpenFlags::TRUNC) {
            if !inode.truncate(0) {
                return EIO.as_isize();
            }
        }

        let file: Arc<dyn File> = if is_fifo_mode(inode_mode) {
            open_fifo_file(&inode, readable, writable)
        } else {
            inode
        };
        let files = current_files();
        let mut inner = files.exclusive_access();
        let fd = match inner.alloc_fd(current_nofile_limit()) {
            Some(fd) => fd,
            None => return EMFILE.as_isize(), //
        };
        inner.set_fd(
            fd,
            file,
            FdFlags::from_bits_truncate(flags as usize),
            flags as usize,
        );
        fd as isize
    } else {
        trace!(
            "kernel:pid[{}] VFS: File '{}' not found",
            task.getpid(),
            path_str
        );
        debug!(
            "kernel:pid[{}] sys_openat: failed path={}",
            task.getpid(),
            path_str
        );
        ENOENT.as_isize()
    }
}
