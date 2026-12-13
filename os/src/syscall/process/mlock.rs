use super::*;

/// 锁定内存页，防止被换出（实际上当前内核没有做 swap 机制）
///
/// 旧实现语义为将共享映射改为私有映射，是错误的
pub fn sys_mlock(start: usize, len: usize) -> isize {
    if len == 0 {
        return 0;
    }
    if start
        .checked_add(len)
        .map_or(true, |end| end >= USER_APP_MAX_SIZE)
    {
        return ENOMEM.as_isize();
    }

    let task = current_task().unwrap();
    let Some(mm) = task.inner_exclusive_access().mm.as_ref().cloned() else {
        return EINVAL.as_isize();
    };
    let result = mm.mlock_range(start, len);
    match result {
        Ok(()) => 0,
        Err(errno) => errno,
    }
}
