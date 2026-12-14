use super::*;

/// 校验 ABI 参数，具体的扩缩容和迁移策略由地址空间管理。
pub fn sys_mremap(
    old_addr: usize,
    old_size: usize,
    new_size: usize,
    flags: usize,
    _new_addr: usize,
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
    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    match mm.mremap(old_addr, old_sz, new_sz, flags & MREMAP_MAYMOVE != 0) {
        Ok(addr) => addr as isize,
        Err(errno) => errno,
    }
}
