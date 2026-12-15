use super::get_task;
use super::proc_stat;
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::mm::MapPermission;
use crate::syscall::errno::Errno;
use core::fmt::Write;

pub(super) struct ProcMapsInode {
    pid: usize,
    ino: u64,
}

impl ProcMapsInode {
    pub(super) fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}
impl VfsInode for ProcMapsInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let mut maps_str = alloc::string::String::new();

        {
            let task = get_task(self.pid).ok_or(Errno::ESRCH)?;
            let mm = task.inner_exclusive_access().mm.clone();
            if let Some(mm) = mm {
                for (range, perm) in mm.mappings() {
                    let r = if perm.contains(MapPermission::R) {
                        'r'
                    } else {
                        '-'
                    };
                    let w = if perm.contains(MapPermission::W) {
                        'w'
                    } else {
                        '-'
                    };
                    let x = if perm.contains(MapPermission::X) {
                        'x'
                    } else {
                        '-'
                    };
                    let p = 'p';
                    let _ = write!(
                        maps_str,
                        "{:08x}-{:08x} {}{}{}{} 00000000 00:00 0\n",
                        range.start, range.end, r, w, x, p
                    );
                }
            }
        }

        let data = maps_str.as_bytes();
        Ok(super::read_slice(data, offset, buf))
    }
}

impl InodeMetadata for ProcMapsInode {
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100444, self.get_size())
    }
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
}

impl InodeDirectory for ProcMapsInode {}

impl InodePages for ProcMapsInode {}
