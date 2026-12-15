use super::proc_stat;
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::syscall::errno::Errno;
use alloc::sync::Arc;

pub(super) struct ProcNsDirInode {
    ino: u64,
}

impl ProcNsDirInode {
    pub(super) fn new() -> Self {
        Self {
            ino: get_next_ino(),
        }
    }
}
impl VfsInode for ProcNsDirInode {
    fn read_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
    fn write_at(&self, _offset: usize, _buf: &[u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
}

impl InodeMetadata for ProcNsDirInode {
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o040555, self.get_size())
    }
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
}

// 保留兼容节点使用的固定编号。目录枚举、查找和 stat 使用同一来源。
const ENTRIES: &[(&str, u64, u8)] = &[
    ("cgroup", 4026531835, 8),
    ("ipc", 4026531839, 8),
    ("mnt", 4026531840, 8),
    ("net", 4026531992, 8),
    ("pid", 4026531836, 8),
    ("user", 4026531837, 8),
    ("uts", 4026531838, 8),
];
impl InodeDirectory for ProcNsDirInode {
    fn getdents(&self, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        super::write_dirents(offset, buf, ENTRIES)
    }
    fn find(&self, name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        let &(_, ino, _) = ENTRIES
            .iter()
            .find(|entry| entry.0 == name)
            .ok_or(Errno::ENOENT)?;
        Ok(Arc::new(ProcNsFileInode { ino }))
    }
}
impl InodePages for ProcNsDirInode {}

struct ProcNsFileInode {
    ino: u64,
}
impl VfsInode for ProcNsFileInode {
    fn read_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Ok(0)
    }
}
impl InodeMetadata for ProcNsFileInode {
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100444, 0)
    }
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
}
impl InodeDirectory for ProcNsFileInode {}
impl InodePages for ProcNsFileInode {}
