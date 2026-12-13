use super::*;

// shm syscalls参考https://www.cnblogs.com/52php/p/5861372.html

pub fn sys_shmget(key: i32, size: usize, flags: i32) -> isize {
    // 获取低9位权限
    let mode = (flags & 0o777) as u16;
    let ipc_flags = ShmFlags::from_bits_truncate(flags & !0o777);

    let (uid, gid) = {
        let task = current_task().unwrap();
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };

    // IPC_PRIVATE 始终创建新段
    if key == 0 {
        if !ipc_flags.contains(ShmFlags::IPC_CREAT) {
            return EINVAL.as_isize();
        }
        let cpid = current_task().unwrap().getpid();
        let ns = current_ipc_namespace();
        let mut ns_lckd = ns.lock();
        let shm = ns_lckd.shm_manager().create_shm(size, key, mode, cpid, uid, gid);
        return shm.get_id() as isize
    }

    // 尝试找到段
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    if let Some(shm) = ns_lckd.shm_manager().get_shm_by_key(key) {
        if ipc_flags.contains(ShmFlags::IPC_EXCL) && ipc_flags.contains(ShmFlags::IPC_CREAT) {
            return EEXIST.as_isize();
        }
        // 权限检查
        let perm = shm.stat.lock().shm_perm;
        let perm_stat = PermStat::new(
            FileMode::from_bits_truncate(perm.mode),
            perm.uid,
            perm.gid,
        );
        perm_stat.current_perm_set();
        if ipc_flags.contains(ShmFlags::SHM_RD) && !perm_stat.can_read(uid, gid) {
            return EACCES.as_isize();
        }
        if ipc_flags.contains(ShmFlags::SHM_WR) && !perm_stat.can_write(uid, gid) {
            return EACCES.as_isize();
        }
        // 成功找到段，返回id
        return shm.get_id() as isize;
    }

    // 不存在，如果指定则创建新段
    if !ipc_flags.contains(ShmFlags::IPC_CREAT) {
        return ENOENT.as_isize();
    }
    if size == 0 || size > SHM_SIZE_LIMIT {
        return EINVAL.as_isize();
    }
    let cpid = current_task().unwrap().getpid();
    let shm = ns_lckd.shm_manager().create_shm(size, key, mode, cpid, uid, gid);
    shm.get_id() as isize
}
