use super::*;

/// 从指定id的消息队列接收消息
/// msgp：消息指针，msgsz：消息大小，msgtyp：类型，msgflg：标志
pub fn sys_msgrcv(msqid: usize, msgp: usize, msgsz: usize, msgtyp: isize, msgflg: usize) -> isize {
    let task = current_task().unwrap();
    let pid = task.getpid();
    let mm = current_user_mm();
    let (uid, gid) = {
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let flags = MsgFlags::from_bits_truncate(msgflg);
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    let msg_man = ns_lckd.msg_manager();
    if let Some(queue) = msg_man.get_queue(msqid as u32) {
        let mut q = queue.lock();
        // 权限检查：需要读权限
        if !ipc_read_check(&q.get_msqid_ds().msg_perm, uid, gid) {
            return EACCES.as_isize();
        }
        match q.get(msgtyp, msgsz, flags, pid) {
            Ok(msg) => {
                let actual_len = msg.mtext.len();
                let copy_len = core::cmp::min(msgsz, actual_len);

                // 写入消息类型
                if !try_translated_write(&mm, msgp as *mut usize, msg.mtype) {
                    return EFAULT.as_isize();
                }

                // 写入消息内容
                if copy_len > 0 {
                    let Some(mut mtext_buf) = translated_user_buffer_mut(
                        &mm,
                        (msgp + core::mem::size_of::<usize>()) as *mut u8,
                        copy_len,
                    ) else {
                        return EFAULT.as_isize();
                    };
                    mtext_buf.write(&msg.mtext[..copy_len]);
                }

                copy_len as isize
            }
            Err(e) => e,
        }
    } else {
        EINVAL.as_isize()
    }
}
