use super::*;

/// 修改断点（调整堆空间）
///
/// addr如果为0表示查询当前断点
pub fn sys_brk(addr: usize) -> isize {
    let task = current_task().unwrap();
    let mm = match task.inner_exclusive_access().mm.as_ref().cloned() {
        Some(mm) => mm,
        None => return EINVAL.as_isize(),
    };
    let current_brk = mm.current_brk();

    trace!(
        "kernel:pid[{}] sys_brk: request addr={:#x}, current_brk={:#x}",
        task.getpid(),
        addr,
        current_brk
    );

    if addr == 0 {
        info!("sys_brk: query current brk, returning 0x{:x}", current_brk);
        return current_brk as isize;
    }

    let result = mmap::do_brk(addr);
    match result {
        Ok(new_brk) => {
            info!("sys_brk: updated brk to 0x{:x}", new_brk);
            new_brk as isize
        }
        Err(no) => {
            warn!("sys_brk: failed to update brk to 0x{:x}", addr);
            no as isize
        }
    }
}
