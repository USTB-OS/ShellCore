//! 进程信息与系统信息虚拟文件。根目录动态枚举 PID，文件内容按读取时的状态生成。
mod links;
mod maps;
mod namespace;
mod process;
mod root;
mod system;

use crate::fs::Stat;
use crate::syscall::errno::Errno;
use crate::syscall::fs::Statfs;
use alloc::sync::Arc;
pub use root::mount_procfs;

fn proc_stat(ino: u64, mode: u32, size: usize) -> Stat {
    Stat {
        ino,
        mode,
        size: size as i64,
        nlink: if mode & 0o170000 == 0o040000 { 2 } else { 1 },
        blksize: 512,
        ..Stat::default()
    }
}

fn proc_statfs() -> Statfs {
    Statfs {
        f_type: 0x01021994,
        f_bsize: 4096,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_fsid: [0, 0],
        f_namelen: 255,
        f_frsize: 4096,
        f_flags: 0,
        f_spare: [0; 4],
    }
}

fn read_slice(data: &[u8], offset: usize, buf: &mut [u8]) -> usize {
    let src = data.get(offset..).unwrap_or_default();
    let n = src.len().min(buf.len());
    buf[..n].copy_from_slice(&src[..n]);
    n
}

const USIZE_DECIMAL_LEN: usize = core::mem::size_of::<usize>() * 3;

fn get_task(pid: usize) -> Option<Arc<crate::task::TaskStruct>> {
    let tasks = crate::process::registry::TID2TCB.exclusive_access();
    tasks
        .values()
        .find(|task| task.getpid() == pid && task.gettid() == pid)
        .or_else(|| tasks.values().find(|task| task.getpid() == pid))
        .cloned()
}

fn pid_name(pid: usize, buf: &mut [u8; USIZE_DECIMAL_LEN]) -> &[u8] {
    let mut value = pid;
    let mut start = buf.len();
    loop {
        start -= 1;
        buf[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &buf[start..];
        }
    }
}

// 动态目录采用条目序号作为游标。通用编码器返回本条长度。
fn write_dirent(
    buf: &mut [u8],
    start: usize,
    index: usize,
    name: &[u8],
    ino: u64,
    kind: u8,
) -> Option<usize> {
    let n =
        super::dir_entry::append_dirent_record(buf, start, ino, (index + 1) as i64, kind, name)?;
    Some(start + n)
}

fn write_dirents(
    offset: &mut usize,
    buf: &mut [u8],
    entries: &[(&str, u64, u8)],
) -> Result<usize, Errno> {
    let mut buf_offset = 0usize;
    while *offset < entries.len() {
        let (name, ino, d_type) = &entries[*offset];
        let Some(next_buf_offset) =
            write_dirent(buf, buf_offset, *offset, name.as_bytes(), *ino, *d_type)
        else {
            break;
        };
        buf_offset = next_buf_offset;
        *offset += 1;
    }
    if buf_offset == 0 && *offset < entries.len() {
        Err(Errno::EINVAL)
    } else {
        Ok(buf_offset)
    }
}
