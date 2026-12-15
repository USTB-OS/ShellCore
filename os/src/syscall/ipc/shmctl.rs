use super::*;

pub fn sys_shmctl(shmid: u32, cmd: usize, buf: usize) -> isize {
    let (uid, gid) = effective_ids();
    let ns = current_ipc_namespace();
    let result = match cmd {
        IPC_STAT => ns
            .segment(shmid)
            .and_then(|segment| segment.stat(uid, gid))
            .and_then(|ds| write_user(&current_user_mm(), buf as *mut ShmidDs, ds)),
        IPC_SET => ns.segment(shmid).and_then(|segment| {
            let ds = read_user(&current_user_mm(), buf as *const ShmidDs)?;
            segment.set(&ds, current_task().unwrap().getpid(), uid, gid)
        }),
        IPC_RMID => ns.remove_segment(shmid, uid),
        _ => Err(EINVAL),
    };
    result.map_or_else(|e| e.as_isize(), |_| 0)
}
