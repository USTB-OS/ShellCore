use super::*;

/// 对消息队列执行控制操作
/// cmd: IPC_STAT / IPC_SET / IPC_RMID
pub fn sys_msgctl(msqid: u32, cmd: usize, buf: usize) -> isize {
    let mm = current_user_mm();
    let (uid, gid) = {
        let task = current_task().unwrap();
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };

    match cmd {
        // 获取状态信息
        IPC_STAT => {
            let ns = current_ipc_namespace();
            let mut ns_lckd = ns.lock();
            let msg_man = ns_lckd.msg_manager();
            if let Some(queue) = msg_man.get_queue(msqid) {
                let q = queue.lock();
                // 权限检查
                if !ipc_read_check(&q.get_msqid_ds().msg_perm, uid, gid) {
                    return EACCES.as_isize();
                }
                let ds = q.get_msqid_ds();
                if !try_translated_write(&mm, buf as *mut MsqidDs, ds) {
                    return EFAULT.as_isize();
                }
                0
            } else {
                EINVAL.as_isize()
            }
        }
        // 设置状态信息
        IPC_SET => {
            let ds = if let Some(d) = try_translated_read(&mm, buf as *const MsqidDs) {
                d
            } else {
                return EFAULT.as_isize();
            };
            let ns = current_ipc_namespace();
            let mut ns_lckd = ns.lock();
            let msg_man = ns_lckd.msg_manager();
            if let Some(queue) = msg_man.get_queue(msqid) {
                let mut q = queue.lock();
                // 权限检查
                // 写或所有者
                if !(ipc_write_check(&q.get_msqid_ds().msg_perm, uid, gid)
                    || ipc_owner_check(&q.get_msqid_ds().msg_perm, uid))
                {
                    return EACCES.as_isize();
                }
                q.apply_ipc_set(&ds);
                0
            } else {
                EINVAL.as_isize()
            }
        }
        // 删除消息队列
        IPC_RMID => {
            let ns = current_ipc_namespace();
            let mut ns_lckd = ns.lock();
            let msg_man = ns_lckd.msg_manager();
            if let Some(queue) = msg_man.get_queue(msqid) {
                let q = queue.lock();
                let has_perm = ipc_owner_check(&q.get_msqid_ds().msg_perm, uid);
                drop(q);
                if !has_perm {
                    return EPERM.as_isize();
                }
                msg_man.remove_queue(msqid);
                0
            } else {
                EINVAL.as_isize()
            }
        }
        _ => EINVAL.as_isize(),
    }
}
