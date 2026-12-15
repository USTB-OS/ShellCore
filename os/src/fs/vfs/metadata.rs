use crate::auth::{FileMode, PermStat};
use crate::fs::{Stat, Statx, TimeSpec};
use crate::syscall::{errno::Errno, fs::Statfs};

pub trait InodeMetadata {
    fn ino(&self) -> u64;
    fn get_size(&self) -> usize;
    fn get_stat(&self) -> Stat;
    fn get_statx(&self) -> Statx {
        crate::fs::stat_to_statx(self.get_stat())
    }
    fn get_perm(&self) -> PermStat {
        let stat = self.get_stat();
        PermStat {
            mode: FileMode::from_bits_truncate(stat.mode as u16),
            uid: stat.uid,
            gid: stat.gid,
        }
    }
    fn set_perm(&self, _perm: PermStat) -> Result<(), Errno> {
        Err(Errno::EROFS)
    }
    fn set_time(&self, _atime: &TimeSpec, _mtime: &TimeSpec) -> Result<(), Errno> {
        Err(Errno::EROFS)
    }
    /// 文件系统自行维护磁盘链接计数。内存文件系统由引用计数管理生命周期。
    fn dec_link_count(&self) {}
    fn statfs(&self) -> Statfs {
        Statfs {
            f_type: 0,
            f_bsize: 0,
            f_blocks: 0,
            f_bfree: 0,
            f_bavail: 0,
            f_files: 0,
            f_ffree: 0,
            f_fsid: [0, 0],
            f_namelen: 255,
            f_frsize: 0,
            f_flags: 0,
            f_spare: [0; 4],
        }
    }
}
