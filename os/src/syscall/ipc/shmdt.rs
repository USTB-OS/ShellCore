use super::*;

/// 分离共享内存段
pub fn sys_shmdt(shmaddr: usize) -> isize {
    let task = current_task().unwrap();
    let pid = task.getpid();
    info!("kernel:pid[{}] sys_shmdt: addr={:#x}", pid, shmaddr);

    if shmaddr == 0 || shmaddr % crate::PAGE_SIZE != 0 {
        return EINVAL.as_isize();
    }

    current_user_mm()
        .detach_shared(shmaddr)
        .map_or_else(|err| err.as_isize(), |_| 0)
}
