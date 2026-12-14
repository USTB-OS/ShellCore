use super::*;

/// 分离共享内存段
pub fn sys_shmdt(shmaddr: usize) -> isize {
    let task = current_task().unwrap();
    let pid = task.getpid();
    info!("kernel:pid[{}] sys_shmdt: addr={:#x}", pid, shmaddr);

    if shmaddr == 0 || shmaddr % crate::PAGE_SIZE != 0 {
        return EINVAL.as_isize();
    }

    // 查找该地址对应的 shmid
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    let shmid = match ns_lckd.shm_manager().take_attach(shmaddr) {
        Some(id) => id,
        None => return EINVAL.as_isize(),
    };

    // 减计数
    if let Some(shm) = ns_lckd.shm_manager().get_shm(shmid) {
        shm.dec_nattch();
    }

    // 释放锁后再 unmap（避免死锁）
    drop(ns_lckd);

    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    match mm.munmap(shmaddr, crate::PAGE_SIZE) {
        Ok(()) => 0,
        Err(_) => EINVAL.as_isize(),
    }
}
