use super::*;

// shm syscalls参考https://www.cnblogs.com/52php/p/5861372.html

pub fn sys_shmget(key: i32, size: usize, flags: i32) -> isize {
    // 获取低9位权限
    let mode = (flags & 0o777) as u16;
    let ipc_flags = ShmFlags::from_bits_truncate(flags);

    let (uid, gid) = {
        let task = current_task().unwrap();
        let cred = task.cred();
        let cred = cred.exclusive_access();
        (cred.euid(), cred.egid())
    };

    // IPC_PRIVATE 始终创建新段
    if key == 0 {
        if size == 0 || size > SHM_SIZE_LIMIT {
            return EINVAL.as_isize();
        }
        let cpid = current_task().unwrap().getpid();
        let ns = current_ipc_namespace();
        let mut ns_lckd = ns.segments();
        let shm = ns_lckd.create_shm(size, key, mode, cpid, uid, gid);
        return shm.get_id() as isize;
    }

    // 尝试找到段
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.segments();
    if let Some(shm) = ns_lckd.get_shm_by_key(key) {
        if ipc_flags.contains(ShmFlags::IPC_EXCL) && ipc_flags.contains(ShmFlags::IPC_CREAT) {
            return EEXIST.as_isize();
        }
        // 权限检查
        let perm = shm.get_perm();
        let permissions =
            PermStat::new(FileMode::from_bits_truncate(perm.mode), perm.uid, perm.gid)
                .permissions_for(uid, gid);

        if ipc_flags.contains(ShmFlags::SHM_RD) && !permissions.r {
            return EACCES.as_isize();
        }
        if ipc_flags.contains(ShmFlags::SHM_WR) && !permissions.w {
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
    let shm = ns_lckd.create_shm(size, key, mode, cpid, uid, gid);
    shm.get_id() as isize
}
