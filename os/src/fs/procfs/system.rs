use super::proc_stat;
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::mm::memory_stats;
use crate::syscall::errno::Errno;

use core::fmt::{self, Write};

struct StackBuffer<'a> {
    buf: &'a mut [u8],
    len: usize,
}
impl<'a> Write for StackBuffer<'a> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let remain = self.buf.len() - self.len;
        if remain < bytes.len() {
            return Err(fmt::Error);
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

/// 这些节点共享只读元数据，动态内容在每次读取时生成。
pub(super) enum SystemInfo {
    MemInfo,
    Uptime,
    Mounts,
    Cgroups,
}

pub(super) struct SystemFile {
    ino: u64,
    kind: SystemInfo,
}

impl SystemFile {
    pub(super) fn new(kind: SystemInfo) -> Self {
        Self {
            ino: get_next_ino(),
            kind,
        }
    }
}

impl VfsInode for SystemFile {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let mut storage = [0; 128];
        let mut writer = StackBuffer {
            buf: &mut storage,
            len: 0,
        };
        let data: &[u8] = match self.kind {
            SystemInfo::MemInfo => {
                let stats = memory_stats();
                let free = stats.free_bytes / 1024;
                write!(
                    writer,
                    "MemTotal:        {} kB\nMemFree:         {} kB\nMemAvailable:    {} kB\n",
                    stats.total_bytes / 1024,
                    free,
                    free
                )
                .map_err(|_| Errno::EOVERFLOW)?;
                &writer.buf[..writer.len]
            }
            SystemInfo::Uptime => {
                let ticks = crate::timer::get_time_us() / 10_000;
                writeln!(writer, "{}.{:02} 0.00", ticks / 100, ticks % 100)
                    .map_err(|_| Errno::EOVERFLOW)?;
                &writer.buf[..writer.len]
            }
            SystemInfo::Mounts => {
                b"rootfs / rootfs rw 0 0\nproc /proc proc rw 0 0\ndevtmpfs /dev devtmpfs rw 0 0\n"
            }
            SystemInfo::Cgroups => b"#subsys_name\thierarchy\tnum_cgroups\tenabled\n",
        };
        Ok(super::read_slice(data, offset, buf))
    }
}

impl InodeMetadata for SystemFile {
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100444, 0)
    }
}
impl InodeDirectory for SystemFile {}
impl InodePages for SystemFile {}
