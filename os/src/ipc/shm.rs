use crate::fs::FileMapping;
use crate::fs::TmpfsFileInode;
use crate::id_allocator::RecycleAllocator;

use super::IpcPerm;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use spin::Mutex;

pub struct ShmManager {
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

    pub fn get_shm_by_key(&self, key: i32) -> Option<Arc<Shm>> {
        self.shms.values().find(|s| s.get_key() == key).cloned()
    }

    pub fn remove_shm(&mut self, id: u32) {
        self.shms.remove(&id);
        self.id_allocator.dealloc(id as usize);
    }
    pub fn create_shm(
        &mut self,
        size: usize,
        key: i32,
        mode: u16,
        cpid: usize,
        uid: u32,
        gid: u32,
    ) -> Arc<Shm> {
        let id = self.id_allocator.alloc();
        // 上溢出检查
        if id > u32::MAX as usize {
            panic!("Too many shared memory segments");
        }
        let shm = Arc::new(Shm::new(id as u32, size, key, mode, cpid, uid, gid));
        self.shms.insert(id as u32, shm.clone());
        shm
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
    pub fn new(id: u32, size: usize, key: i32, mode: u16, cpid: usize, uid: u32, gid: u32) -> Self {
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
    pub fn get_id(&self) -> u32 {
        self.id
    }
    pub fn get_size(&self) -> usize {
        self.stat.lock().shm_segsz
    }
    pub fn get_key(&self) -> i32 {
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
    pub fn get_stat(&self) -> ShmidDs {
        *self.stat.lock()
    }
    pub fn set_lpid(&self, pid: usize) {
        self.stat.lock().shm_lpid = pid;
    }
    pub fn set_perm_fields(&self, uid: u32, gid: u32, mode: u16) {
        let mut s = self.stat.lock();
        s.shm_perm.uid = uid;
        s.shm_perm.gid = gid;
        s.shm_perm.mode = mode;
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
