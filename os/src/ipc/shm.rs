use crate::fs::FileMapping;
use crate::fs::TmpfsFileInode;
use crate::id_allocator::RecycleAllocator;

use super::IpcPerm;
use crate::errno::{Errno, Errno::*};

const SHM_SIZE_LIMIT: usize = 16 * 1024 * 1024;
const IPC_CREAT: i32 = 0o1000;
const IPC_EXCL: i32 = 0o2000;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use spin::Mutex;

pub(super) struct ShmManager {
    id_allocator: RecycleAllocator,
    // id->Shm
    shms: BTreeMap<u32, Arc<Shm>>,
}

impl ShmManager {
    pub fn new() -> Self {
        Self {
            id_allocator: RecycleAllocator::new(),
            shms: BTreeMap::new(),
        }
    }
    pub fn get_shm(&self, id: u32) -> Option<Arc<Shm>> {
        self.shms.get(&id).cloned()
    }

    pub(super) fn remove_shm(&mut self, id: u32, uid: u32) -> Result<(), Errno> {
        let shm = self.shms.get(&id).ok_or(EINVAL)?;
        if !shm.get_perm().owned_by(uid) {
            return Err(EPERM);
        }
        self.shms.remove(&id);
        self.id_allocator.dealloc(id as usize);
        Ok(())
    }

    pub(super) fn get_or_create(
        &mut self,
        key: i32,
        size: usize,
        flags: i32,
        pid: usize,
        uid: u32,
        gid: u32,
    ) -> Result<u32, Errno> {
        // IPC_PRIVATE 跳过按键查找，但和普通新段使用同一个分配路径。
        if key != 0 {
            if let Some(shm) = self.shms.values().find(|s| s.get_key() == key) {
                if flags & IPC_EXCL != 0 && flags & IPC_CREAT != 0 {
                    return Err(EEXIST);
                }
                if size > shm.get_size() {
                    return Err(EINVAL);
                }
                let allowed = shm.get_perm().permissions_for(uid, gid);
                if (flags & 0o444 != 0 && !allowed.r) || (flags & 0o222 != 0 && !allowed.w) {
                    return Err(EACCES);
                }
                return Ok(shm.id);
            }
            if flags & IPC_CREAT == 0 {
                return Err(ENOENT);
            }
        }
        if size == 0 || size > SHM_SIZE_LIMIT {
            return Err(EINVAL);
        }
        let slot = self.id_allocator.alloc();
        let Ok(id) = u32::try_from(slot) else {
            self.id_allocator.dealloc(slot);
            return Err(ENOSPC);
        };
        let mode = (flags & 0o777) as u16;
        self.shms
            .insert(id, Arc::new(Shm::new(id, size, key, mode, pid, uid, gid)));
        Ok(id)
    }
}

/// 对应 Linux shmid_ds
#[derive(
    zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy, Default,
)]
#[repr(C)]
pub struct ShmidDs {
    pub shm_perm: IpcPerm,
    pub shm_segsz: usize,
    pub shm_atime: usize,
    pub shm_dtime: usize,
    pub shm_ctime: usize,
    pub shm_cpid: usize,
    pub shm_lpid: usize,
    // 当前连接数，即被映射到多少个进程
    pub shm_nattch: usize,
}

pub struct Shm {
    id: u32,
    // 状态信息，注意和inode stat不同
    stat: Mutex<ShmidDs>,
    inode: Arc<TmpfsFileInode>,
}

impl Shm {
    fn new(id: u32, size: usize, key: i32, mode: u16, cpid: usize, uid: u32, gid: u32) -> Self {
        let mut perm = IpcPerm::default();
        perm.key = key;
        perm.mode = mode;
        perm.uid = uid;
        perm.cuid = uid;
        perm.cgid = gid;
        perm.gid = gid;

        let stat = ShmidDs {
            shm_perm: perm,
            shm_segsz: size,
            shm_atime: 0,
            shm_dtime: 0,
            shm_ctime: 0,
            shm_cpid: cpid,
            shm_lpid: 0,
            shm_nattch: 0,
        };
        let inode = Arc::new(TmpfsFileInode::with_size(0o777, size));
        Self {
            id,
            stat: Mutex::new(stat),
            inode,
        }
    }
    fn get_size(&self) -> usize {
        self.stat.lock().shm_segsz
    }
    fn get_key(&self) -> i32 {
        self.stat.lock().shm_perm.key
    }
    fn inc_nattch(&self) {
        self.stat.lock().shm_nattch += 1;
    }
    fn dec_nattch(&self) {
        let mut stat = self.stat.lock();
        if stat.shm_nattch > 0 {
            stat.shm_nattch -= 1;
        }
    }
    pub fn get_perm(&self) -> IpcPerm {
        self.stat.lock().shm_perm
    }
    pub(crate) fn stat(&self, uid: u32, gid: u32) -> Result<ShmidDs, Errno> {
        let stat = self.stat.lock();
        if !stat.shm_perm.permissions_for(uid, gid).r {
            return Err(EACCES);
        }
        Ok(*stat)
    }
    pub fn set_lpid(&self, pid: usize) {
        self.stat.lock().shm_lpid = pid;
    }
    pub(crate) fn set(&self, ds: &ShmidDs, pid: usize, uid: u32, gid: u32) -> Result<(), Errno> {
        let mut s = self.stat.lock();
        if !s.shm_perm.owned_by(uid) && !s.shm_perm.permissions_for(uid, gid).w {
            return Err(EACCES);
        }
        s.shm_perm.uid = ds.shm_perm.uid;
        s.shm_perm.gid = ds.shm_perm.gid;
        s.shm_perm.mode = ds.shm_perm.mode;
        s.shm_lpid = pid;
        Ok(())
    }
    pub(crate) fn mapping(&self, writable: bool) -> FileMapping {
        FileMapping::new(self.inode.clone(), writable)
    }
}

// One lease per attachment. Split VMAs share it, fork creates a fresh lease.
struct Attachment(Arc<Shm>);
impl Drop for Attachment {
    fn drop(&mut self) {
        self.0.dec_nattch();
    }
}
impl crate::mm::MappingLease for Attachment {
    fn fork(&self) -> Arc<dyn crate::mm::MappingLease> {
        self.0.attach()
    }
}
impl Shm {
    pub(crate) fn attach(self: &Arc<Self>) -> Arc<dyn crate::mm::MappingLease> {
        self.inc_nattch();
        Arc::new(Attachment(self.clone()))
    }
}
