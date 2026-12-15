use super::*;
use crate::mm::mmap;

/// 内存映射
///
/// 参数说明：
/// 1. 长度不能为0，且地址必须页对齐
/// 2. 非匿名映射必须提供合法文件，且检查优先级高于长度
/// 3. 匿名映射不保证地址，且不允许提供文件
/// 4. 如果是非匿名，要求prot必须至少有PROT_READ
///
///
/// 参数检查由sys_mmap完成
pub fn sys_mmap(start: usize, len: usize, port: i32, flags: i32, fd: i32, off: usize) -> isize {
    info!("kernel:pid[{}] sys_mmap called with start={:#x}, len={:#x}, prot={:#x}, flags={:#x}, fd={}, off={:#x}",
        current_task().unwrap().getpid(), start, len, port, flags, fd, off);

    // MAP_SHARED_VALIDATE (0x03): 等同于 MAP_SHARED 但需要校验所有 flag 位已知
    // 必须在 from_bits_truncate 之前检查，因为 truncate 会丢弃未知位
    if (flags & mmap::MAP_SHARED_VALIDATE) == mmap::MAP_SHARED_VALIDATE {
        let all_known = mmap::MMapFlags::all().bits();
        if (flags & !all_known) != 0 {
            return Errno::EOPNOTSUPP.as_isize();
        }
    }

    let mmap_flags = mmap::MMapFlags::from_bits_truncate(flags);
    let is_anonymous = mmap_flags.contains(mmap::MMapFlags::MAP_ANONYMOUS);
    let is_shared = mmap_flags.contains(mmap::MMapFlags::MAP_SHARED);

    // 要求flg不能为空
    if mmap_flags == MMapFlags::MAP_FILE {
        return Errno::EINVAL.as_isize();
    }

    let mmap_prot = mmap::MMapProt::from_bits_truncate(port);
    let read = mmap_prot.contains(mmap::MMapProt::PROT_READ);
    let write = mmap_prot.contains(mmap::MMapProt::PROT_WRITE);


    // 检查并提取文件对象
    let file_inner = if !is_anonymous {
        if fd < 0 {
            return Errno::EBADF.as_isize();
        }
        let task = current_task().unwrap();
        let files = task.inner_exclusive_access().files.clone();
        let files = files.exclusive_access();
        let fd_usize = fd as usize;

        if fd_usize < files.fds.len() {
            if let Some(file) = &files.fds[fd_usize].file {
                Some(file.clone())
            } else {
                return Errno::EBADF.as_isize();
            }
        } else {
            return Errno::EBADF.as_isize();
        }
    } else {
        None
    };

    // 地址合法性检查
    if start.checked_add(len).map_or(true, |end| end >= USER_APP_MAX_SIZE)
        || start % PAGE_SIZE != 0
    {
        return Errno::EINVAL.as_isize();
    }

    // 文件偏移需要页对齐
    if off % PAGE_SIZE != 0 {
        return Errno::EINVAL.as_isize();
    }

    // 长度不能为0
    if len == 0 {
        return Errno::EINVAL.as_isize();
    }

    // 文件权限检查
    if let Some(file) = &file_inner {
        if !file.readable() {
            return Errno::EACCES.as_isize();
        }
        if is_shared && write && !file.writable() {
            return Errno::EACCES.as_isize();
        }
    }

    let backing = match file_inner {
        Some(file) => match crate::fs::FileMapping::from_file(file.as_ref()) {
            Ok(mapping) => Some(mapping),
            Err(err) => return err.as_isize(),
        },
        None => None,
    };
    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    let ret = match mm.mmap(start, len, mmap_prot, mmap_flags, backing, off) {
        Ok(addr) => addr,
        Err(errno) => return errno.as_isize(),
    };

    debug!("[kernel] sys_mmap: mapped addr=0x{:x} for start=0x{:x}, len=0x{:x}, prot={:?}, flags={:?}", ret, start, len, mmap_prot, mmap_flags);

    // 处理 MAP_LOCKED：记录锁定的内存量（用于 /proc/self/status VmLck）
    // 目前是伪实现，只单纯记录，实际上没“阻止换出”
    // 但是当前内核没有真正的swap，所以也不需要阻止换出（所有页都在内存中）
    if mmap_flags.contains(mmap::MMapFlags::MAP_LOCKED) {
        let task = current_task().unwrap();
        let mut inner = task.inner_exclusive_access();
        inner.locked_bytes = inner.locked_bytes.saturating_add(len);
    }

    ret as isize
}
