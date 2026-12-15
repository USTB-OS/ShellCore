//! 内存文件系统。每个节点独立持有元数据，文件数据按页延迟分配。
mod directory;
mod file;
mod symlink;

pub use directory::TmpfsDirInode;
pub use file::TmpfsFileInode;
pub(super) use symlink::TmpfsSymlink;

use crate::auth::PermStat;
use crate::fs::{get_next_ino, Stat, TimeSpec};
use spin::Mutex;

struct Metadata(Mutex<Stat>);

impl Metadata {
    fn new(mode: u32, nlink: u32, blksize: i32) -> Self {
        Self(Mutex::new(Stat {
            ino: get_next_ino(),
            mode,
            nlink,
            blksize,
            ..Stat::default()
        }))
    }
    fn snapshot(&self) -> Stat {
        *self.0.lock()
    }
    fn ino(&self) -> u64 {
        self.0.lock().ino
    }
    fn set_perm(&self, perm: PermStat) {
        let mut stat = self.0.lock();
        stat.mode = perm.mode.bits() as u32;
        stat.uid = perm.uid;
        stat.gid = perm.gid;
    }
    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) {
        let mut stat = self.0.lock();
        stat.atime_sec = atime.tv_sec as i64;
        stat.atime_nsec = atime.tv_nsec as i64;
        stat.mtime_sec = mtime.tv_sec as i64;
        stat.mtime_nsec = mtime.tv_nsec as i64;
    }
}
