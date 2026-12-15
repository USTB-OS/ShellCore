use super::*;

pub fn sys_shmget(key: i32, size: usize, flags: i32) -> isize {
    let (uid, gid) = effective_ids();
    let pid = current_task().unwrap().getpid();
    current_ipc_namespace()
        .shmget(key, size, flags, pid, uid, gid)
        .map_or_else(|e| e.as_isize(), |id| id as isize)
}
