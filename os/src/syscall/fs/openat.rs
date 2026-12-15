use super::*;

pub fn sys_openat(dirfd: isize, path: *const u8, flags: u32, mode: u32) -> isize {
    let task = current_task().unwrap();
    let mm = current_user_mm();
    let path_str = match read_path(&mm, path) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    const O_TMPFILE: u32 = 0x400000;
    let (readable, writable) = match flags & 0x3 {
        0x0 => (true, false), // O_RDONLY
        0x1 => (false, true), // O_WRONLY
        0x2 => (true, true),  // O_RDWR
        _ => (true, true),
    };

    let start_dentry = match path_base(dirfd, &path_str) {
        Ok(value) => value,
        Err(err) => return err.as_isize(),
    };
    if (flags & O_TMPFILE) != 0 {
        let target_dentry = match start_dentry.find_tree(&path_str, true) {
            Ok(dentry) => dentry,
            Err(err) => return err.as_isize(),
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
        let anon_file = Arc::new(OSInode::new(readable, writable, anon_dentry));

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
    let inode = match open_file(start_dentry, path_str.as_str(), open_flags, mask) {
        Ok(inode) => inode,
        Err(err) => return err.as_isize(),
    };
    let inode_mode = inode.inode().get_stat().mode;
    let inode_type = inode_mode & S_IFMT;
    const O_PATH: u32 = 0o10000000;
    if open_flags.is_nofollow() && inode_type == 0o120000 && flags & O_PATH == 0 {
        return ELOOP.as_isize();
    }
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
        if let Err(err) = inode.inode().truncate(0) {
            return err.as_isize();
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
}
