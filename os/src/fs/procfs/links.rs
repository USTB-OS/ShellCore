use super::proc_stat;
use super::{get_task, pid_name, USIZE_DECIMAL_LEN};
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::syscall::errno::Errno;

pub(super) struct ProcExeSymlinkInode {
    pid: usize,
    ino: u64,
}

impl ProcExeSymlinkInode {
    pub(super) fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for ProcExeSymlinkInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let Some(task) = get_task(self.pid) else {
            return Err(Errno::ESRCH);
        };
        let inner = task.inner_exclusive_access();
        let data = inner.exe_path.as_bytes();
        Ok(super::read_slice(data, offset, buf))
    }
}

impl InodeMetadata for ProcExeSymlinkInode {
    fn get_size(&self) -> usize {
        get_task(self.pid)
            .map(|task| task.inner_exclusive_access().exe_path.len())
            .unwrap_or_default()
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o120777, self.get_size())
    }
}

impl InodeDirectory for ProcExeSymlinkInode {}

impl InodePages for ProcExeSymlinkInode {}

pub(super) struct ProcSelfSymlinkInode {
    ino: u64,
}

impl ProcSelfSymlinkInode {
    pub(super) fn new() -> Self {
        Self {
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for ProcSelfSymlinkInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let pid = crate::task::current_task().unwrap().getpid();
        let mut target_buf = [0u8; USIZE_DECIMAL_LEN];
        let data = pid_name(pid, &mut target_buf);

        Ok(super::read_slice(data, offset, buf))
    }
}

impl InodeMetadata for ProcSelfSymlinkInode {
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o120777, self.get_size())
    }
    fn get_size(&self) -> usize {
        let pid = crate::task::current_task().unwrap().getpid();
        let mut target_buf = [0u8; USIZE_DECIMAL_LEN];
        pid_name(pid, &mut target_buf).len()
    }
    fn ino(&self) -> u64 {
        self.ino
    }
}

impl InodeDirectory for ProcSelfSymlinkInode {}

impl InodePages for ProcSelfSymlinkInode {}
