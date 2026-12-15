use super::Metadata;
use crate::auth::PermStat;
use crate::fs::{InodeDirectory, InodeMetadata, InodePages, Stat, TimeSpec, VfsInode};
use crate::syscall::errno::Errno;
use alloc::string::String;

pub(in crate::fs) struct TmpfsSymlink {
    target: String,
    stat: Metadata,
}
impl VfsInode for TmpfsSymlink {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let target_bytes = self.target.as_bytes();
        if offset >= target_bytes.len() {
            return Ok(0);
        }
        let copy_len = core::cmp::min(buf.len(), target_bytes.len() - offset);
        buf[..copy_len].copy_from_slice(&target_bytes[offset..offset + copy_len]);
        Ok(copy_len)
    }
}

impl InodeMetadata for TmpfsSymlink {
    fn get_size(&self) -> usize {
        self.target.len()
    }
    fn get_stat(&self) -> Stat {
        let mut stat = self.stat.snapshot();
        stat.size = self.target.len() as i64;
        stat
    }
    fn set_perm(&self, perm: PermStat) -> Result<(), Errno> {
        self.stat.set_perm(perm);
        Ok(())
    }
    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) -> Result<(), Errno> {
        self.stat.set_time(atime, mtime);
        Ok(())
    }
    fn ino(&self) -> u64 {
        self.stat.ino()
    }
}

impl InodeDirectory for TmpfsSymlink {}

impl InodePages for TmpfsSymlink {}
impl TmpfsSymlink {
    pub(in crate::fs) fn new(target: String) -> Self {
        Self {
            target,
            stat: Metadata::new(0o120777, 1, 4096),
        }
    }
}
