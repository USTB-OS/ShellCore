use super::*;

pub fn sys_msgget(key: u32, msgflg: usize) -> isize {
    let (uid, gid) = effective_ids();
    current_ipc_namespace()
        .msgget(key, msgflg, uid, gid)
        .map_or_else(|e| e.as_isize(), |id| id as isize)
}
