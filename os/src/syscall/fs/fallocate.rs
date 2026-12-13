use super::*;

/// 预分配文件空间
/// Linux: int fallocate(int fd, int mode, off_t offset, off_t len)
pub fn sys_fallocate(fd: usize, mode: usize, offset: i64, len: i64) -> isize {
    const FALLOC_FL_KEEP_SIZE: usize = 0x01;

    let files = current_files();
    let inner = files.exclusive_access();

    if fd >= inner.fds.len() {
        return EBADF.as_isize();
    }

    if let Some(file) = &inner.fds[fd].file {
        if !file.writable() {
            return EBADF.as_isize();
        }
        // 仅支持 mode=0 和 FALLOC_FL_KEEP_SIZE
        if mode != 0 && mode != FALLOC_FL_KEEP_SIZE {
            return EOPNOTSUPP.as_isize();
        }
        drop(inner);

        if offset < 0 || len <= 0 {
            return EINVAL.as_isize();
        }
        // 溢出检查
        if let Some(end) = offset.checked_add(len) {
            if end < 0 {
                return EFBIG.as_isize();
            }
        } else {
            return EFBIG.as_isize();
        }

        // tmpfs/ext4 按需分配，预分配为空操作
        return 0;
    }

    EBADF.as_isize()
}
