use super::*;

/// 附加共享内存段
///
/// 将 shmid 标识的共享内存段附加到调用进程的地址空间
/// 参数:
///   shmid - 共享内存标识符
///   shmaddr - 建议的附加地址（NULL 表示内核决定）
///   shmflg - 标志位
///
/// 成功返回附加地址
pub fn sys_shmat(shmid: usize, shmaddr: usize, shmflg: i32) -> isize {
    const SHM_RDONLY: i32 = 0o10000;
    const SHM_RND: i32 = 0o20000;

    info!(
        "kernel:pid[{}] sys_shmat: shmid={}, addr={:#x}, flg={:#o}",
        current_task().unwrap().getpid(),
        shmid,
        shmaddr,
        shmflg
    );

    // 获取共享内存段
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.segments();
    let shm = match ns_lckd.get_shm(shmid as u32) {
        Some(s) => s,
        None => return EINVAL.as_isize(),
    };

    drop(ns_lckd);
    let shm_perm = shm.get_perm();

    // 权限检查
    let (uid, gid) = {
        let task = current_task().unwrap();
        let cred = task.cred();
        let cred = cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let is_readonly = (shmflg & SHM_RDONLY) != 0;
    let permissions = PermStat::new(
        FileMode::from_bits_truncate(shm_perm.mode),
        shm_perm.uid,
        shm_perm.gid,
    )
    .permissions_for(uid, gid);

    if !permissions.r {
        return EACCES.as_isize();
    }
    if !is_readonly && !permissions.w {
        return EACCES.as_isize();
    }

    // 确定附加地址
    let attach_addr = if shmaddr == 0 {
        // 由内核选择地址，通过 mmap 自动分配
        0
    } else if (shmflg & SHM_RND) != 0 {
        // SHM_RND: 向下对齐到 SHMLBA（通常等于 PAGE_SIZE）
        shmaddr & !(crate::PAGE_SIZE - 1)
    } else {
        if shmaddr % crate::PAGE_SIZE != 0 {
            return EINVAL.as_isize();
        }
        shmaddr
    };

    // 使用 mmap 分配虚拟地址空间并映射
    let prot = if is_readonly {
        mmap::MMapProt::PROT_READ
    } else {
        mmap::MMapProt::PROT_READ | mmap::MMapProt::PROT_WRITE
    };
    let mm = current_user_mm();
    let result = mm.attach_shared(attach_addr, prot, shm.mapping(!is_readonly), shm.attach());
    match result {
        Ok(addr) => {
            shm.set_lpid(current_task().unwrap().getpid());
            addr as isize
        }
        Err(e) => e.as_isize(),
    }
}
