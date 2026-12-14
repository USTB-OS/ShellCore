use super::*;

/// mincore - 查询虚拟地址范围内各页当前是否驻留。
///
/// 匿名 mmap 采用惰性分配，因此只有已经建立有效 PTE 的页返回驻留位 1；
/// 地址范围仍必须完整落在现有 VMA 中，否则按 Linux 语义返回 ENOMEM。
pub fn sys_mincore(addr: usize, len: usize, vec: *mut u8) -> isize {
    if addr % PAGE_SIZE != 0 {
        return EINVAL.as_isize();
    }
    if len == 0 {
        return 0;
    }
    let Some(end) = addr.checked_add(len) else {
        return ENOMEM.as_isize();
    };
    if end > USER_APP_MAX_SIZE || vec.is_null() {
        return if vec.is_null() {
            EFAULT.as_isize()
        } else {
            ENOMEM.as_isize()
        };
    }

    let Some(mm) = crate::process::try_current_user_mm() else {
        return ENOMEM.as_isize();
    };
    let residency = match mm.page_residency(addr, len) {
        Ok(bits) => bits,
        Err(errno) => return errno.as_isize(),
    };
    let Ok(mut output) = crate::mm::pin_user_writable(&mm, vec, residency.len()) else {
        return EFAULT.as_isize();
    };
    output.write(&residency);
    0
}
