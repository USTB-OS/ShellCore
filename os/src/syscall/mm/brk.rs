use super::*;

/// 修改断点（调整堆空间）
///
/// addr如果为0表示查询当前断点
pub fn sys_brk(addr: usize) -> isize {
    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    match mm.brk(addr) {
        Ok(value) => value as isize,
        Err(errno) => errno,
    }
}
