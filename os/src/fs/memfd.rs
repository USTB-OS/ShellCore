use crate::fs::{InodeDirectory, InodeMetadata, InodePages, VfsInode};
use crate::syscall::errno::Errno;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use spin::Mutex;

use super::ino::get_next_ino;

use crate::auth::{FileMode, PermStat};
use crate::mm::{frame_alloc, FrameTracker, PageSize};

// 内存文件，后续用户可以mmap到用户空间
pub struct MemFdInode {
    ino: u64,
    /// 物理页帧列表，需保证顺序
    phys_pages: Mutex<Vec<FrameTracker>>,
    /// 每个物理页的大小
    page_size: PageSize,
    /// 当前文件的逻辑大小
    file_size: Mutex<usize>,
    perms: Mutex<PermStat>,
}

impl MemFdInode {
    pub fn new(page_size: PageSize) -> Self {
        Self {
            ino: get_next_ino(),
            phys_pages: Mutex::new(Vec::new()),
            page_size,
            file_size: Mutex::new(0),
            perms: Mutex::new(PermStat::new(FileMode::from_bits_truncate(0o100777), 0, 0)),
        }
    }
    /// 获取页大小
    pub fn page_size(&self) -> PageSize {
        self.page_size
    }
    /// 获取物理页列表（用于 mmap 建立映射）
    pub fn get_phys_pages(&self) -> Vec<FrameTracker> {
        self.phys_pages.lock().iter().map(|f| f.clone()).collect()
    }
}

impl VfsInode for MemFdInode {
    fn read_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        let pages = self.phys_pages.lock();
        let len = buf.len().min(self.file_size.lock().saturating_sub(offset));
        let ps = self.page_size.size();
        let mut done = 0;
        while done < len {
            let pos = offset + done;
            let start = pos % ps;
            let n = (len - done).min(ps - start);
            let dst = &mut buf[done..done + n];
            if let Some(page) = pages.get(pos / ps) {
                dst.copy_from_slice(&page.get_bytes_array()[start..start + n]);
            } else {
                // truncate 扩展的区域尚未分配物理页。
                dst.fill(0);
            }
            done += n;
        }
        Ok(done)
    }
    fn write_at(&self, offset: usize, buf: &[u8]) -> Result<usize, Errno> {
        if buf.is_empty() {
            return Ok(0);
        }
        let end = offset.checked_add(buf.len()).ok_or(Errno::EFBIG)?;
        if end > isize::MAX as usize {
            return Err(Errno::EFBIG);
        }
        let ps = self.page_size.size();
        let mut pages = self.phys_pages.lock();
        let old_len = pages.len();
        let additional = end.div_ceil(ps).saturating_sub(old_len);
        pages.try_reserve(additional).map_err(|_| Errno::ENOMEM)?;
        for _ in 0..additional {
            let Some(frame) = frame_alloc(self.page_size) else {
                pages.truncate(old_len);
                return Err(Errno::ENOMEM);
            };
            pages.push(frame);
        }
        let mut done = 0;
        while done < buf.len() {
            let pos = offset + done;
            let start = pos % ps;
            let n = (buf.len() - done).min(ps - start);
            pages[pos / ps].get_bytes_array()[start..start + n]
                .copy_from_slice(&buf[done..done + n]);
            done += n;
        }
        let mut size = self.file_size.lock();
        *size = (*size).max(end);
        Ok(done)
    }
    fn truncate(&self, len: usize) -> Result<(), Errno> {
        let ps = self.page_size.size();
        let needed_pages = len.div_ceil(ps);
        let mut phys_pages = self.phys_pages.lock();
        let mut file_size = self.file_size.lock();

        let old_size = *file_size;
        *file_size = len;

        if len < old_size {
            // 收缩：释放超出部分的物理页
            phys_pages.truncate(needed_pages);
            if len % ps != 0 {
                if let Some(frame) = phys_pages.get(len / ps) {
                    frame.get_bytes_array()[len % ps..].fill(0);
                }
            }
        }
        // 扩张：惰性分配，不预分配物理页（后续 write 时会分配）
        Ok(())
    }
}

impl InodeMetadata for MemFdInode {
    fn get_size(&self) -> usize {
        *self.file_size.lock()
    }
    fn ino(&self) -> u64 {
        self.ino
    }
    fn get_perm(&self) -> PermStat {
        self.perms.lock().clone()
    }
    fn set_perm(&self, perm: PermStat) -> Result<(), Errno> {
        *self.perms.lock() = perm;
        Ok(())
    }
    fn get_stat(&self) -> super::Stat {
        let perms = self.get_perm();
        let size = self.get_size();
        super::Stat {
            dev: 0,
            ino: self.ino,
            mode: perms.mode.bits() as u32,
            nlink: 1,
            uid: perms.uid,
            gid: perms.gid,
            rdev: 0,
            __pad: 0,
            size: size as i64,
            blksize: self.page_size.size() as i32,
            __pad2: 0,
            blocks: ((size as i64) + 511) / 512,
            atime_sec: 0,
            atime_nsec: 0,
            mtime_sec: 0,
            mtime_nsec: 0,
            ctime_sec: 0,
            ctime_nsec: 0,
            __unused: [0; 2],
        }
    }
    fn get_statx(&self) -> super::Statx {
        let perms = self.get_perm();
        let size = self.get_size();
        super::Statx {
            stx_mask: 0,
            stx_blksize: self.page_size.size() as u32,
            stx_attributes: 0,
            stx_nlink: 1,
            stx_uid: perms.uid,
            stx_gid: perms.gid,
            stx_mode: perms.mode.bits(),
            __spare0: [0; 1],
            stx_ino: self.ino as u64,
            stx_size: size as u64,
            stx_blocks: ((size as u64) + 511) / 512,
            stx_attributes_mask: 0,
            ..Default::default()
        }
    }
}

impl InodeDirectory for MemFdInode {}

impl InodePages for MemFdInode {}

use super::{Dentry, OSInode};

/// Create an anonymous memfd and return its file description.
///
/// A memfd name is descriptive only. Publishing it below a shared directory
/// would turn equal names into the same file and incorrectly make anonymous
/// files visible during directory enumeration.
pub fn create_memfd(name: &str, page_size: PageSize) -> Arc<OSInode> {
    let readable = true;
    let writable = true;
    let vfs_inode: Arc<dyn VfsInode> = Arc::new(MemFdInode::new(page_size));
    let dentry = Dentry::new(name.into(), vfs_inode, Weak::new());
    Arc::new(OSInode::new(readable, writable, false, dentry))
}
