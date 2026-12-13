use super::*;

pub fn sys_shmctl(shmid: u32, cmd: usize, buf: usize) -> isize {
    use crate::ipc::shm::ShmidDs;
    let mm = current_user_mm();
    let (uid, gid) = {
        let task = current_task().unwrap();
        let inner = task.inner_exclusive_access();
        let cred = inner.cred.exclusive_access();
        (cred.euid(), cred.egid())
    };
    let ns = current_ipc_namespace();
    let mut ns_lckd = ns.lock();

    let shm = match ns_lckd.shm_manager().get_shm(shmid) {
        Some(s) => s,
        None => return EINVAL.as_isize(),
    };

    match cmd {
        IPC_STAT => {
            if !ipc_read_check(&shm.get_perm(), uid, gid) {
                return EACCES.as_isize();
            }
            let ds = shm.get_stat();
            if !try_translated_write(&mm, buf as *mut ShmidDs, ds) {
                return EFAULT.as_isize();
            }
            0
        }
        IPC_SET => {
            let ds: ShmidDs = match try_translated_read(&mm, buf as *const ShmidDs) {
                Some(d) => d,
                None => return EFAULT.as_isize(),
            };
            if !ipc_owner_check(&shm.get_perm(), uid)
                && !ipc_write_check(&shm.get_perm(), uid, gid)
            {
                return EACCES.as_isize();
            }
            shm.set_perm_fields(ds.shm_perm.uid, ds.shm_perm.gid, ds.shm_perm.mode);
            shm.set_lpid(current_task().unwrap().getpid());
            0
        }
        IPC_RMID => {
            if !ipc_owner_check(&shm.get_perm(), uid) {
                return EPERM.as_isize();
            }
            ns_lckd.shm_manager().remove_shm(shmid);
            0
        }
        _ => EINVAL.as_isize(),
    }
}
