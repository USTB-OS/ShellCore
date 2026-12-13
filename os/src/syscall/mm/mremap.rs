use super::*;
use crate::mm::mmap;

/// mremap - 扩大/缩小/移动内存映射
///
/// 目前实现：
/// - 缩小：直接 munmap 尾部；
/// - 扩大且尾部空闲：原地扩展（匿名映射）；
/// - 否则若带 MREMAP_MAYMOVE：私有匿名映射优先零拷贝移动 PTE/帧；
///   其他映射暂时回退为新映射 + 拷贝 + 解除旧映射；
/// - MREMAP_FIXED 暂未实现，返回 EINVAL。
pub fn sys_mremap(
    old_addr: usize,
    old_size: usize,
    new_size: usize,
    flags: usize,
    new_addr: usize,
) -> isize {
    let page = PAGE_SIZE;
    if old_addr % page != 0
        || old_size == 0
        || new_size == 0
        || old_addr.checked_add(old_size).map_or(true, |e| e >= USER_APP_MAX_SIZE)
        || (flags & !(MREMAP_MAYMOVE | MREMAP_FIXED)) != 0
    {
        return EINVAL.as_isize();
    }
    if flags & MREMAP_FIXED != 0 {
        // 固定地址重映射暂不支持
        return EINVAL.as_isize();
    }

    let Some(old_sz) = old_size.checked_add(page - 1).map(|size| size & !(page - 1)) else {
        return EINVAL.as_isize();
    };
    let Some(new_sz) = new_size.checked_add(page - 1).map(|size| size & !(page - 1)) else {
        return EINVAL.as_isize();
    };
    if old_sz == new_sz {
        return old_addr as isize;
    }

    // 缩小：解除尾部映射
    if new_sz < old_sz {
        if mmap::do_munmap(old_addr + new_sz, old_sz - new_sz).is_ok() {
            return old_addr as isize;
        }
        return EINVAL.as_isize();
    }

    // 扩大：优先原地扩展
    {
        let task = current_task().unwrap();
        let mm = task
            .inner_exclusive_access()
            .mm
            .as_ref()
            .cloned()
            .ok_or(EINVAL.as_isize());
        if let Ok(mm) = mm {
            let ret = mm.mremap_inplace(old_addr, old_sz, new_sz);
            if let Ok(addr) = ret {
                return addr as isize;
            }
        }
    }

    if flags & MREMAP_MAYMOVE == 0 {
        return ENOMEM.as_isize();
    }

    // 移动私有匿名 VMA 时，PTE 和 FrameTracker 可以直接换到新地址，
    // 不需要触及用户数据，也不会把懒分配页提前 fault-in。
    let mm = current_user_mm();
    match mm.mremap_move_private_anon(old_addr, old_sz, new_sz) {
        Ok(addr) => return addr as isize,
        Err(errno) if errno != EINVAL.as_isize() => return errno,
        Err(_) => {
            // 文件映射、共享匿名映射和非完整 VMA 尚未具备可移动的
            // backing/共享身份协议，保留下面的兼容性回退。
        }
    }

    // 兼容性回退：新映射 + 拷贝 + 解除旧映射。
    let new_addr = match mmap::do_mmap(
        0,
        new_sz,
        mmap::MMapProt::PROT_READ | mmap::MMapProt::PROT_WRITE,
        mmap::MMapFlags::MAP_PRIVATE | mmap::MMapFlags::MAP_ANONYMOUS,
        None,
        0,
    ) {
        Ok(addr) => addr,
        Err(errno) => return errno,
    };

    let copy_len = old_sz;
    let mm = current_user_mm();
    let Some(src) = crate::mm::page_table::translated_user_buffer(
        &mm,
        old_addr as *const u8,
        copy_len,
    ) else {
        let _ = mmap::do_munmap(new_addr, new_sz);
        return EFAULT.as_isize();
    };
    let Some(dst) = crate::mm::page_table::translated_user_buffer_mut(
        &mm,
        new_addr as *mut u8,
        copy_len,
    ) else {
        let _ = mmap::do_munmap(new_addr, new_sz);
        return EFAULT.as_isize();
    };
    let copied = src.read_into_buffer(dst) as usize;
    if copied != copy_len {
        let _ = mmap::do_munmap(new_addr, new_sz);
        return EFAULT.as_isize();
    }

    mmap::do_munmap(old_addr, old_sz).ok();
    new_addr as isize
}
