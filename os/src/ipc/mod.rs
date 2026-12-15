//! IPC 进程间通信
//! pipe等被归于文件系统内容，暂时不放在这里

pub mod msg;
pub mod namespace;
pub mod shm;

/// System V IPC 权限信息
#[derive(
    zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy, Default,
)]
#[repr(C)]
pub struct IpcPerm {
    pub key: i32,
    pub uid: u32,
    pub gid: u32,
    pub cuid: u32,
    pub cgid: u32,
    pub mode: u16,
    pub __pad1: u16,
    pub seq: u16,
    pub __pad2: u16,
    pub __pad3: u32,
    pub __unused1: u64,
    pub __unused2: u64,
}

impl IpcPerm {
    pub(crate) fn owned_by(&self, uid: u32) -> bool {
        uid == 0 || uid == self.uid || uid == self.cuid
    }
    pub(crate) fn permissions_for(&self, uid: u32, gid: u32) -> crate::auth::PermSet {
        use crate::auth::{FileMode, PermStat};
        PermStat::new(FileMode::from_bits_truncate(self.mode), self.uid, self.gid)
            .permissions_for(uid, gid)
    }
}
