use super::proc_stat;
use super::{
    get_task, links::ProcExeSymlinkInode, maps::ProcMapsInode, namespace::ProcNsDirInode,
    write_dirents,
};
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::process::TaskStatus;
use crate::syscall::errno::Errno;
use crate::syscall::fs::Statfs;
use alloc::{format, sync::Arc};

fn proc_state_char(status: TaskStatus) -> char {
    match status {
        TaskStatus::Running | TaskStatus::Ready => 'R',
        TaskStatus::Blocked | TaskStatus::BlockSaving => 'S',
        TaskStatus::Zombie => 'Z',
        TaskStatus::UnInit => 'S',
    }
}

pub(super) struct ProcPidDirInode {
    pid: usize,
    ino: u64,
}

impl ProcPidDirInode {
    pub(super) fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for ProcPidDirInode {
    // --- 目录占位方法 ---
    fn read_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
    fn write_at(&self, _offset: usize, _buf: &[u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
}

impl InodeMetadata for ProcPidDirInode {
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o040555, self.get_size())
    }
    fn statfs(&self) -> Statfs {
        super::proc_statfs()
    }
}

impl InodeDirectory for ProcPidDirInode {
    fn find(&self, name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        match name {
            // 当查找 oom_score_adj 时，返回一个绑定了该 PID 的特殊文件
            "oom_score_adj" => Ok(Arc::new(OomScoreAdjInode::new(self.pid))),
            "exe" => Ok(Arc::new(ProcExeSymlinkInode::new(self.pid))),
            "stat" => Ok(Arc::new(ProcStatInode::new(self.pid))),
            "status" => Ok(Arc::new(ProcStatusInode::new(self.pid))),
            "ns" => Ok(Arc::new(ProcNsDirInode::new())),
            "maps" => Ok(Arc::new(ProcMapsInode::new(self.pid))),

            _ => Err(Errno::ENOENT),
        }
    }
    fn getdents(&self, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let entries = [
            ("exe", (12000 + self.pid) as u64, 10u8),
            ("maps", 8888u64, 8u8),
            ("ns", 2u64, 4u8),
            ("oom_score_adj", 998u64, 8u8),
            ("stat", (11000 + self.pid) as u64, 8u8),
            ("status", 999u64, 8u8),
        ];
        write_dirents(offset, buf, &entries)
    }
}

impl InodePages for ProcPidDirInode {}

struct ProcStatInode {
    pid: usize,
    ino: u64,
}

impl ProcStatInode {
    fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for ProcStatInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let Some(task) = get_task(self.pid) else {
            return Err(Errno::ESRCH);
        };
        let (ppid, state) = {
            let inner = task.inner_exclusive_access();
            (
                inner.parent.upgrade().map_or(0, |parent| parent.getpid()),
                proc_state_char(inner.state),
            )
        };
        let stat_line = format!(
            "{} ({}) {} {} 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n",
            self.pid,
            "oscomp_proc",
            state,
            ppid,
        );
        let data = stat_line.as_bytes();
        Ok(super::read_slice(data, offset, buf))
    }
}

impl InodeMetadata for ProcStatInode {
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100444, self.get_size())
    }
    fn statfs(&self) -> Statfs {
        super::proc_statfs()
    }
}

impl InodeDirectory for ProcStatInode {}

impl InodePages for ProcStatInode {}
struct OomScoreAdjInode {
    pid: usize,
    ino: u64,
}

impl OomScoreAdjInode {
    fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for OomScoreAdjInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let task = get_task(self.pid).ok_or(Errno::ESRCH)?;
        let score = task.inner_exclusive_access().oom_score_adj;

        // 格式化为字符串
        let score_str = format!("{}\n", score);
        let score_bytes = score_str.as_bytes();

        // 处理偏移和复制给用户态
        Ok(super::read_slice(score_bytes, offset, buf))
    }
    fn write_at(&self, _offset: usize, buf: &[u8]) -> Result<usize, Errno> {
        let value = core::str::from_utf8(buf)
            .map_err(|_| Errno::EINVAL)?
            .trim()
            .parse::<i32>()
            .map_err(|_| Errno::EINVAL)?;
        if !(-1000..=1000).contains(&value) {
            return Err(Errno::EINVAL);
        }
        let task = get_task(self.pid).ok_or(Errno::ESRCH)?;
        task.inner_exclusive_access().oom_score_adj = value;
        Ok(buf.len())
    }
    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        Ok(())
    }
}

impl InodeMetadata for OomScoreAdjInode {
    fn get_size(&self) -> usize {
        0
    }
    // O_TRUNC 打开对该伪文件无意义，直接成功
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100666, self.get_size())
    }
    fn statfs(&self) -> Statfs {
        super::proc_statfs()
    }
}

impl InodeDirectory for OomScoreAdjInode {}

impl InodePages for OomScoreAdjInode {}
struct ProcStatusInode {
    pid: usize,
    ino: u64,
}

impl ProcStatusInode {
    fn new(pid: usize) -> Self {
        Self {
            pid,
            ino: get_next_ino(),
        }
    }
}

impl VfsInode for ProcStatusInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let task = match get_task(self.pid) {
            Some(task) => task,
            None => return Err(Errno::ESRCH),
        };

        let (uid, euid, gid, egid, locked_kb) = {
            let cred = task.inner_exclusive_access().cred.clone();
            let cred = cred.exclusive_access();
            (cred.uid(), cred.euid(), cred.gid(), cred.egid(), 0)
        };

        let status_str = format!(
            "Name:\toscomp_proc\nState:\tR (running)\nUid:\t{}\t{}\t{}\t{}\nGid:\t{}\t{}\t{}\t{}\nGroups:\t0\nVmLck:\t{:>8} kB\n",
            uid, euid, uid, uid,
            gid, egid, gid, gid,
            locked_kb
        );

        let status_bytes = status_str.as_bytes();

        Ok(super::read_slice(status_bytes, offset, buf))
    }
}

impl InodeMetadata for ProcStatusInode {
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_stat(&self) -> Stat {
        proc_stat(self.ino, 0o100444, self.get_size())
    }
}

impl InodeDirectory for ProcStatusInode {}

impl InodePages for ProcStatusInode {}
