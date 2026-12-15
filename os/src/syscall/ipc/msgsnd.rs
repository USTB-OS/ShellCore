use super::*;

/// 向指定id的消息队列发送消息
/// msgp：用户空间地址，msgsz：大小，msgflg：标志
pub fn sys_msgsnd(msqid: usize, msgp: usize, msgsz: usize, msgflg: usize) -> isize {
    let task = current_task().unwrap();
    let pid = task.getpid();
    let mm = current_user_mm();
    let (uid, gid) = {
        let cred = task.cred();
        let cred = cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let flags = MsgFlags::from_bits_truncate(msgflg);

    // 参数合法性检查
    if msgsz > crate::ipc::msg::MSG_MAX_BYTES {
        return EINVAL.as_isize();
    }

    // 读取消息类型
    let mtype = if let Ok(m) = read_user(&mm, msgp as *const isize) {
        m
    } else {
        return EFAULT.as_isize();
    };
    // mtype 必须 > 0
    if mtype <= 0 {
        return EINVAL.as_isize();
    }

    // 读取消息内容
    let msgtptr = msgp + core::mem::size_of::<usize>();
    let Ok(msg_buf) = pin_user_readable(&mm, msgtptr as *const u8, msgsz) else {
        return EFAULT.as_isize();
    };
    let mut text = vec![0u8; msg_buf.len()];
    msg_buf.read(&mut text);

    // 构造消息结构体
    let msg = Msg::new(mtype as usize, text);

    // 存入队列
    let ns = current_ipc_namespace();
    let mut msg_man = ns.messages();
    if let Some(queue) = msg_man.get_queue(msqid as u32) {
        let mut q = queue.state.lock();
        // 权限检查
        if !ipc_write_check(&q.get_msqid_ds().msg_perm, uid, gid) {
            return EACCES.as_isize();
        }
        drop(q);
        drop(msg_man);
        queue
            .send(msg, flags, pid)
            .map_or_else(|e| e.as_isize(), |_| 0)
    } else {
        EINVAL.as_isize()
    }
}
