use super::Metadata;
use super::{TmpfsFileInode, TmpfsSymlink};
use crate::auth::PermStat;
use crate::fs::dir_entry::{append_dirent_record, dirent_type_from_mode};
use crate::fs::{InodeDirectory, InodeMetadata, InodePages, Stat, TimeSpec, VfsInode};
use crate::syscall::errno::Errno;
use crate::syscall::fs::Statfs;
use alloc::string::{String, ToString};
use alloc::{collections::BTreeMap, sync::Arc};
use spin::Mutex;

/// 临时目录inode
pub struct TmpfsDirInode {
    entries: Mutex<BTreeMap<String, Arc<dyn VfsInode>>>,
    stat: Metadata,
}

impl TmpfsDirInode {
    fn insert_new(&self, name: &str, inode: Arc<dyn VfsInode>) -> Result<Arc<dyn VfsInode>, Errno> {
        let mut entries = self.entries.lock();
        if entries.contains_key(name) {
            return Err(Errno::EEXIST);
        }
        entries.insert(name.to_string(), inode.clone());
        Ok(inode)
    }

    pub fn new(mode: u32) -> Self {
        let full_mode = 0o040000 | (mode & 0o7777); // S_IFDIR
        Self {
            entries: Mutex::new(BTreeMap::new()),
            stat: Metadata::new(full_mode, 2, 512),
        }
    }
    pub(in crate::fs) fn insert(&self, name: String, inode: Arc<dyn VfsInode>) {
        self.entries.lock().insert(name, inode);
    }
}

impl VfsInode for TmpfsDirInode {
    fn read_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
    fn write_at(&self, _offset: usize, _buf: &[u8]) -> Result<usize, Errno> {
        Err(Errno::EISDIR)
    }
}

impl InodeMetadata for TmpfsDirInode {
    fn get_size(&self) -> usize {
        0
    }
    fn ino(&self) -> u64 {
        self.stat.ino()
    }
    fn get_stat(&self) -> Stat {
        self.stat.snapshot()
    }
    fn set_perm(&self, perm: PermStat) -> Result<(), Errno> {
        self.stat.set_perm(perm);
        Ok(())
    }
    fn statfs(&self) -> Statfs {
        Statfs {
            f_type: 0x01021994, // Tmpfs 的魔数
            f_bsize: 4096,
            f_blocks: 0, // 内存文件系统，块数为 0 即可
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
    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) -> Result<(), Errno> {
        self.stat.set_time(atime, mtime);
        Ok(())
    }
}

impl InodeDirectory for TmpfsDirInode {
    fn find(&self, name: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        self.entries.lock().get(name).cloned().ok_or(Errno::ENOENT)
    }
    fn create_file(&self, name: &str, mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        let new_file: Arc<dyn VfsInode> = Arc::new(TmpfsFileInode::new(mode));
        self.insert_new(name, new_file)
    }
    fn create_dir(&self, name: &str, mode: u32) -> Result<Arc<dyn VfsInode>, Errno> {
        let new_dir: Arc<dyn VfsInode> = Arc::new(TmpfsDirInode::new(mode));
        self.insert_new(name, new_dir)
    }
    fn delete_dir_entry(&self, name: &str) -> Result<u64, Errno> {
        let mut entries = self.entries.lock();
        entries
            .remove(name)
            .map(|inode| inode.ino())
            .ok_or(Errno::ENOENT)
    }
    fn getdents(&self, offset: &mut usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let entries = self.entries.lock();
        let mut buf_offset = 0usize;
        let mut next_offset = *offset;

        for (name, inode) in entries.iter().skip(next_offset) {
            let stat = inode.get_stat();
            let Some(written) = append_dirent_record(
                buf,
                buf_offset,
                stat.ino,
                (next_offset + 1) as i64,
                dirent_type_from_mode(stat.mode),
                name.as_bytes(),
            ) else {
                break;
            };
            buf_offset += written;
            next_offset += 1;
        }

        *offset = next_offset;

        if buf_offset == 0 && next_offset < entries.len() {
            Err(Errno::EINVAL)
        } else {
            Ok(buf_offset)
        }
    }
    fn create_symlink(&self, name: &str, target: &str) -> Result<Arc<dyn VfsInode>, Errno> {
        self.insert_new(name, Arc::new(TmpfsSymlink::new(target.to_string())))
    }
    fn directory_is_empty(&self) -> Result<bool, Errno> {
        Ok(self.entries.lock().is_empty())
    }
}

impl InodePages for TmpfsDirInode {}
