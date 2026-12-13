use super::*;

/// personality 系统调用 (#92)
/// 设置/查询当前进程的执行域标志。
/// - persona == 0xffffffff: 只查询不修改，返回当前值
/// - 其他值: 设置新 persona 并返回旧值
/// 目前支持的标志: UNAME26 (0x0020000) 影响 uname() 的 release 字段输出
pub fn sys_personality(persona: usize) -> isize {
    let task = current_task().unwrap();
    let mut inner = task.inner_exclusive_access();
    let old = inner.personality;
    // persona == 0xffffffff 表示仅查询，不修改
    if persona != 0xffffffff {
        inner.personality = persona;
    }
    old as isize
}
