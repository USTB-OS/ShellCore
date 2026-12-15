use super::*;

/// 创建匿名内存文件
pub fn sys_memfd_create(name: *const u8, flags: u32) -> isize {
    #[cfg(target_arch = "riscv64")]
    {
        let flags = match MemfdFlags::from_bits(flags) {
            Some(f) => f,
            None => return EINVAL.as_isize(),
        };

        // 解析页大小
        let page_size = {
            if flags.contains(MemfdFlags::MFD_HUGETLB) {
                match flags.intersection(MemfdFlags::MFD_HUGE_MASK) {
                    // 不支持的巨页大小
                    MemfdFlags::MFD_HUGE_64KB
                    | MemfdFlags::MFD_HUGE_512KB
                    | MemfdFlags::MFD_HUGE_1MB
                    | MemfdFlags::MFD_HUGE_8MB
                    | MemfdFlags::MFD_HUGE_16MB
                    | MemfdFlags::MFD_HUGE_32MB
                    | MemfdFlags::MFD_HUGE_256MB
                    | MemfdFlags::MFD_HUGE_512MB
                    | MemfdFlags::MFD_HUGE_2GB
                    | MemfdFlags::MFD_HUGE_16GB => {
                        return ENODEV.as_isize(); // 不支持的巨页大小返回没有设备
                    }
                    MemfdFlags::MFD_HUGE_2MB => PageSize::Page2M,
                    MemfdFlags::MFD_HUGE_1GB => PageSize::Page1G,
                    _ => return EINVAL.as_isize(),
                }
            } else {
                PageSize::Page4K
            }
        };

        let task = current_task().unwrap();
        let mm = current_user_mm();
        let name_str = {
            if let Ok(s) = read_user_string(&mm, name, USER_STRING_MAX_LEN) {
                s
            } else {
                return EFAULT.as_isize();
            }
        };

        // 创建 memfd 文件（只创建 inode + dentry，不映射 VPN）
        let file = crate::fs::memfd::create_memfd(&name_str, page_size);

        let files = current_files();
        let mut inner = files.exclusive_access();
        let fd = match inner.alloc_fd(current_nofile_limit()) {
            Some(fd) => fd,
            None => return EMFILE.as_isize(),
        };
        inner.set_fd(
            fd,
            file,
            if flags.contains(MemfdFlags::MFD_CLOEXEC) {
                FdFlags::CLOEXEC
            } else {
                FdFlags::empty()
            },
            O_RDWR as usize,
        );

        trace!(
            "kernel:pid[{}] sys_memfd_create: name='{}', page_size={:?}, fd={}",
            task.getpid(),
            name_str,
            page_size,
            fd
        );
        fd as isize
    }

    #[cfg(not(target_arch = "riscv64"))]
    {
        ENOSYS.as_isize() // 龙芯暂时没做大页 TLB 重填
    }
}
