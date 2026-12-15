use super::*;

pub fn sys_msgctl(msqid: u32, cmd: usize, buf: usize) -> isize {
    let (uid, gid) = effective_ids();
    let ns = current_ipc_namespace();
    let result = match cmd {
        IPC_STAT => ns
            .message_queue(msqid)
            .and_then(|queue| queue.stat(uid, gid))
            .and_then(|ds| write_user(&current_user_mm(), buf as *mut MsqidDs, ds)),
        IPC_SET => read_user(&current_user_mm(), buf as *const MsqidDs)
            .and_then(|ds| ns.message_queue(msqid)?.set(&ds, uid, gid)),
        IPC_RMID => ns.remove_queue(msqid, uid),
        _ => Err(EINVAL),
    };
    result.map_or_else(|e| e.as_isize(), |_| 0)
}
