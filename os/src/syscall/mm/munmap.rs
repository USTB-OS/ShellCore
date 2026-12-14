use super::*;

pub fn sys_munmap(start: usize, len: usize) -> isize {
    // 参数检查：地址必须页对齐，长度不能为0，且映射区域不能超过用户空间上限
    if start.checked_add(len).map_or(true, |end| end >= USER_APP_MAX_SIZE)
        || start % PAGE_SIZE != 0
        || len == 0
    {
        return EINVAL.as_isize();
    }

    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    if mm.munmap(start, len).is_ok() {
        0
    } else {
        EINVAL.as_isize()
    }
}
