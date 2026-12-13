use super::*;

/// 查询消息队列id，根据flg决定是否新建
pub fn sys_msgget(key: u32, msgflg: usize) -> isize {
    let (flags, mode) = msgget_flags_from(msgflg);
    let (uid, gid) = {
        let task = current_task().unwrap();
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    let msg_man = ns_lckd.msg_manager();
    let result = msg_man.msgget(key, flags, mode, uid, gid);
    // 找到队列，权限检查
    if result > 0 {
        let need_rd = flags.contains(MsgGetFlags::MSG_RD);
        let need_wr = flags.contains(MsgGetFlags::MSG_WR);
        if need_rd || need_wr {
            if let Some(queue) = msg_man.get_queue(result as u32) {
                let q = queue.lock();
                let perm = &q.get_msqid_ds().msg_perm;
                if need_rd && !ipc_read_check(perm, uid, gid) {
                    return EACCES.as_isize();
                }
                if need_wr && !ipc_write_check(perm, uid, gid) {
                    return EACCES.as_isize();
                }
            }
        }
    }
    result
}
