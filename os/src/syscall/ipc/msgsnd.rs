use super::*;

/// 向指定id的消息队列发送消息
/// msgp：用户空间地址，msgsz：大小，msgflg：标志
pub fn sys_msgsnd(msqid: usize, msgp: usize, msgsz: usize, msgflg: usize) -> isize {
    let task = current_task().unwrap();
    let pid = task.getpid();
    let mm = current_user_mm();
    let (uid, gid) = {
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let _flags = MsgFlags::from_bits_truncate(msgflg);

    // 参数合法性检查
    if msgsz as isize > 0x7FFFFFFF || (msgsz as isize) < 0 {
        return EINVAL.as_isize();
    }

    // 读取消息类型
    let mtype = if let Some(m) = try_translated_read(&mm, msgp as *const isize) {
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
    let Some(msg_buf) = translated_user_buffer(&mm, msgtptr as *const u8, msgsz) else {
        return EFAULT.as_isize();
    };
    let mut text = vec![0u8; msg_buf.len()];
    msg_buf.read(&mut text);

    // 构造消息结构体
    let msg = Msg::new(mtype as usize, text);

    // 存入队列
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();
    let msg_man = ns_lckd.msg_manager();
    if let Some(queue) = msg_man.get_queue(msqid as u32) {
        let mut q = queue.lock();
        // 权限检查
        if !ipc_write_check(&q.get_msqid_ds().msg_perm, uid, gid) {
            return EACCES.as_isize();
        }
        q.add(msg, pid).map(|_| 0).unwrap_or_else(|e| e)
    } else {
        EINVAL.as_isize()
    }
}
