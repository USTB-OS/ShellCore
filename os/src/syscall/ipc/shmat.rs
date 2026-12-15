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

    info!("kernel:pid[{}] sys_shmat: shmid={}, addr={:#x}, flg={:#o}",
        current_task().unwrap().getpid(), shmid, shmaddr, shmflg);

    // 获取共享内存段
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    let shm = match ns_lckd.shm_manager().get_shm(shmid as u32) {
        Some(s) => s,
        None => return EINVAL.as_isize(),
    };

    let shm_size = shm.get_size();
    let shm_perm = shm.get_perm();

    // 权限检查
    let (uid, gid) = {
        let task = current_task().unwrap();
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let is_readonly = (shmflg & SHM_RDONLY) != 0;
    let perm_stat = PermStat::new(
        FileMode::from_bits_truncate(shm_perm.mode),
        shm_perm.uid,
        shm_perm.gid,
    );
    perm_stat.current_perm_set();
    if !perm_stat.can_read(uid, gid) {
        return EACCES.as_isize();
    }
    if !is_readonly && !perm_stat.can_write(uid, gid) {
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
    let mmap_flags = mmap::MMapFlags::MAP_SHARED;

    let mapping = shm.mapping(!is_readonly);

    let Some(mm) = crate::process::try_current_user_mm() else {
        return EINVAL.as_isize();
    };
    let mapped_addr = match mm.mmap(attach_addr, shm_size, prot, mmap_flags, Some(mapping), 0) {
        Ok(addr) => addr,
        Err(e) => return e.as_isize(),
    };

    // 记录映射关系，供 shmdt 查找
    ns_lckd.shm_manager().record_attach(shmid as u32, mapped_addr);
    // 更新附加计数
    shm.inc_nattch();
    shm.set_lpid(current_task().unwrap().getpid());

    mapped_addr as isize
}
