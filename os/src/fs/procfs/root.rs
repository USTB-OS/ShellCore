use super::proc_stat;
use super::{
    get_task,
    links::ProcSelfSymlinkInode,
    pid_name,
    process::ProcPidDirInode,
    system::{SystemFile, SystemInfo},
    write_dirent, USIZE_DECIMAL_LEN,
};
use crate::fs::{dir_entry::dirent_type_from_mode, TmpfsDirInode, TmpfsFileInode, ROOT_DENTRY};
use crate::fs::{get_next_ino, InodeDirectory, InodeMetadata, InodePages, Stat, VfsInode};
use crate::syscall::errno::Errno;
use crate::syscall::fs::Statfs;
use alloc::{collections::BTreeMap, string::String, sync::Arc};

fn list_process_ids() -> alloc::vec::Vec<usize> {
    let mut pids = crate::process::registry::TID2TCB
        .exclusive_access()
        .values()
        .map(|task| task.getpid())
        .collect::<alloc::vec::Vec<_>>();
    pids.sort_unstable();
    pids.dedup();
    // Directory names are sorted lexicographically, not numerically.  Keep
    // only PID values in the snapshot and compare their decimal names using
    // stack storage rather than allocating one String per PID.
    pids.sort_unstable_by(|left, right| {
        let mut left_buf = [0u8; USIZE_DECIMAL_LEN];
        let mut right_buf = [0u8; USIZE_DECIMAL_LEN];
        pid_name(*left, &mut left_buf).cmp(pid_name(*right, &mut right_buf))
    });
    pids
}

struct ProcRootInode {
    static_entries: BTreeMap<String, Arc<dyn VfsInode>>,
    ino: u64,
}
impl ProcRootInode {
    fn new() -> Self {
        Self {
            static_entries: BTreeMap::new(),
            ino: get_next_ino(),
        }
    }
    fn insert_static(&mut self, name: String, inode: Arc<dyn VfsInode>) {
        self.static_entries.insert(name, inode);
    }
}

impl VfsInode for ProcRootInode {
    fn read_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
    fn write_at(&self, _offset: usize, _buf: &[u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
}

impl InodeMetadata for ProcRootInode {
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

impl InodeDirectory for ProcRootInode {
    fn find(&self, name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        if let Some(entry) = self.static_entries.get(name) {
            return Ok(entry.clone());
        }
        if let Ok(pid) = name.parse::<usize>() {
            if get_task(pid).is_some() {
                return Ok(Arc::new(ProcPidDirInode::new(pid)));
            }
        }

        Err(Errno::ENOENT)
    }
    fn cache_lookup_results(&self) -> bool {
        // Process IDs can appear and disappear without a Dentry namespace
        // mutation, so both positive and negative results would go stale.
        false
    }
    fn getdents(&self, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let pids = list_process_ids();
        let mut static_iter = self.static_entries.iter();
        let mut static_entry = static_iter.next();
        let mut pid_index = 0usize;
        let mut entry_index = 0usize;
        let mut buf_offset = 0usize;

        while static_entry.is_some() || pid_index < pids.len() {
            let mut pid_buf = [0u8; USIZE_DECIMAL_LEN];
            let next_pid_name = pids.get(pid_index).map(|pid| pid_name(*pid, &mut pid_buf));
            let use_static = match (&static_entry, next_pid_name) {
                (Some((name, _)), Some(pid_name)) => name.as_bytes() <= pid_name,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };

            if entry_index < *offset {
                if use_static {
                    static_entry = static_iter.next();
                } else {
                    pid_index += 1;
                }
                entry_index += 1;
                continue;
            }

            let next_buf_offset = if use_static {
                let (name, inode) = static_entry.expect("static entry must be present");
                let stat = inode.get_stat();
                write_dirent(
                    buf,
                    buf_offset,
                    entry_index,
                    name.as_bytes(),
                    stat.ino,
                    dirent_type_from_mode(stat.mode),
                )
            } else {
                let pid = pids[pid_index];
                write_dirent(
                    buf,
                    buf_offset,
                    entry_index,
                    next_pid_name.expect("PID entry must be present"),
                    (10000 + pid) as u64,
                    4,
                )
            };
            let Some(next_buf_offset) = next_buf_offset else {
                break;
            };

            buf_offset = next_buf_offset;
            entry_index += 1;
            *offset = entry_index;
            if use_static {
                static_entry = static_iter.next();
            } else {
                pid_index += 1;
            }
        }

        if buf_offset == 0
            && entry_index == *offset
            && (static_entry.is_some() || pid_index < pids.len())
        {
            Err(Errno::EINVAL)
        } else {
            Ok(buf_offset)
        }
    }
}

impl InodePages for ProcRootInode {}

pub fn mount_procfs() {
    let mut proc_root = ProcRootInode::new();
    let sys_dir = Arc::new(TmpfsDirInode::new(0o777));
    let kernel_dir = Arc::new(TmpfsDirInode::new(0o777));
    kernel_dir.insert(
        String::from("tainted"),
        Arc::new(TmpfsFileInode::new_with_data(b"0\n")),
    );
    kernel_dir.insert(
        String::from("pid_max"),
        Arc::new(TmpfsFileInode::new_with_data(b"32768\n")),
    );
    sys_dir.insert(String::from("kernel"), kernel_dir);
    proc_root.insert_static(String::from("sys"), sys_dir);
    for (name, kind) in [
        ("meminfo", SystemInfo::MemInfo),
        ("uptime", SystemInfo::Uptime),
        ("mounts", SystemInfo::Mounts),
        ("cgroups", SystemInfo::Cgroups),
    ] {
        proc_root.insert_static(String::from(name), Arc::new(SystemFile::new(kind)));
    }
    proc_root.insert_static(String::from("self"), Arc::new(ProcSelfSymlinkInode::new()));
    ROOT_DENTRY.mount_child(String::from("proc"), Arc::new(proc_root));

    info!("[VFS] /proc/meminfo, uptime, mounts, and /proc/self/maps mounted successfully!");
}
