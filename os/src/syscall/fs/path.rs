//! 系统调用层负责用户指针和 dirfd，遍历交给 VFS。
use super::{current_files, current_pwd, AT_FDCWD};
use crate::fs::{Dentry, PATH_MAX_LEN, ROOT_DENTRY};
use crate::mm::{read_user_string, MemorySet, UserCStringError};
use crate::syscall::errno::Errno;
use alloc::{string::String, sync::Arc};

pub(crate) fn read_path(mm: &MemorySet, ptr: *const u8) -> Result<String, Errno> {
    read_user_string(mm, ptr, PATH_MAX_LEN - 1).map_err(|err| match err {
        UserCStringError::TooLong => Errno::ENAMETOOLONG,
        UserCStringError::Invalid => Errno::EFAULT,
    })
}

pub(crate) fn path_base(dirfd: isize, path: &str) -> Result<Arc<Dentry>, Errno> {
    if path.starts_with('/') {
        return Ok(ROOT_DENTRY.clone());
    }
    if path.is_empty() {
        return Err(Errno::ENOENT);
    }
    // C 库可能把 int 参数零扩展到寄存器宽度。
    let dirfd = dirfd as i32 as isize;
    if dirfd == AT_FDCWD {
        return Ok(current_pwd());
    }
    let files = current_files();
    let file = files
        .exclusive_access()
        .fds
        .get(dirfd as usize)
        .and_then(|entry| entry.file.clone())
        .ok_or(Errno::EBADF)?;
    let entry = file.get_dentry().ok_or(Errno::ENOTDIR)?;
    if !entry.inode.get_stat().permissions().mode.is_dir() {
        return Err(Errno::ENOTDIR);
    }
    Ok(entry)
}

pub(crate) fn lookup_at(dirfd: isize, path: &str, follow: bool) -> Result<Arc<Dentry>, Errno> {
    path_base(dirfd, path)?.find_tree(path, follow)
}

pub(crate) fn parent_at(dirfd: isize, path: &str) -> Result<(Arc<Dentry>, String), Errno> {
    path_base(dirfd, path)?.resolve_parent(path)
}
