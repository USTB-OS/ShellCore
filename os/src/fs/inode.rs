#[allow(unused)]
use crate::syscall::errno::Errno;
use super::File;
use super::VfsInode;
use crate::auth::PermStat;
use crate::fs::file_tree::*;
use crate::fs::TimeSpec;
use crate::mm::PhysPageNum;
use crate::mm::UserBuffer;
use crate::task::current_task;
use alloc::string::String;
use alloc::sync::Arc;
use bitflags::*;
use core::any::Any;
use spin::Mutex;

pub struct OSInode {
    readable: bool,
    writable: bool,
    append: bool,
    inner: Mutex<OSInodeInner>,
    pub dentry: Arc<Dentry>,
}

pub struct OSInodeInner {
    offset: usize, //记录当前文件的读写偏移量，read/write系统调用会更新这个偏移量
    dirent_overlay: Option<DirentOverlayCursor>,
}

/// Per-open-directory enumeration state. The mount snapshot makes one
/// `getdents` stream internally consistent even if the namespace changes
/// while userspace is draining it.
struct DirentOverlayCursor {
    mounted_children: alloc::vec::Vec<(String, Arc<Dentry>)>,
    /// A lower record with this name has already been rewritten to represent
    /// the mount, so it must not be appended again after lower enumeration.
    shadowed: alloc::vec::Vec<bool>,
    lower_done: bool,
    mounted_offset: usize,
}

impl DirentOverlayCursor {
    fn new(mounted_children: alloc::vec::Vec<(String, Arc<Dentry>)>) -> Self {
        Self {
            shadowed: alloc::vec![false; mounted_children.len()],
            mounted_children,
            lower_done: false,
            mounted_offset: 0,
        }
    }
}
// 判断文件类型的函数，返回值对应 Linux dirent 结构体中的 d_type 字段
fn dirent_type_from_mode(mode: u32) -> u8 {
    match mode & 0o170000 {
        0o010000 => 1,  // FIFO / named pipe -> DT_FIFO
        0o020000 => 2,  // character device -> DT_CHR
        0o040000 => 4,  // directory -> DT_DIR
        0o060000 => 6,  // block device -> DT_BLK
        0o100000 => 8,  // regular file -> DT_REG
        0o120000 => 10, // symbolic link -> DT_LNK
        0o140000 => 12, // Unix domain socket -> DT_SOCK
        _ => 0,
    }
}
// 把目录项写到用户缓冲区的函数，返回写了多少字节
fn append_dirent_record(
    buf: &mut [u8],
    buf_offset: usize,
    inode_id: u64,
    next_offset: i64,
    d_type: u8,
    name: &str,
) -> Option<usize> {
    let name_bytes = name.as_bytes();
    let name_len = name_bytes.len().min(255);
    let total_len = 19 + name_len + 1;
    let d_reclen = (total_len + 7) & !7;
    let end = buf_offset.checked_add(d_reclen)?;
    if end > buf.len() {
        return None;
    }

    buf[buf_offset..buf_offset + 8].copy_from_slice(&inode_id.to_ne_bytes());
    buf[buf_offset + 8..buf_offset + 16].copy_from_slice(&next_offset.to_ne_bytes());
    buf[buf_offset + 16..buf_offset + 18].copy_from_slice(&(d_reclen as u16).to_ne_bytes());
    buf[buf_offset + 18] = d_type;
    buf[buf_offset + 19..buf_offset + 19 + name_len]
        .copy_from_slice(&name_bytes[..name_len]);
    buf[buf_offset + 19 + name_len..end].fill(0);
    Some(d_reclen)
}

/// Validate packed linux_dirent64-compatible records produced by a lower
/// filesystem. The caller must not advance its cursor before this succeeds.
fn validate_dirent_records(buf: &[u8], byte_len: usize) -> bool {
    if byte_len > buf.len() {
        return false;
    }

    let mut offset = 0usize;
    while offset < byte_len {
        if byte_len - offset < 20 {
            return false;
        }
        let reclen = u16::from_ne_bytes([buf[offset + 16], buf[offset + 17]]) as usize;
        if reclen < 20 || reclen % 8 != 0 {
            return false;
        }
        let Some(end) = offset.checked_add(reclen) else {
            return false;
        };
        if end > byte_len || !buf[offset + 19..end].contains(&0) {
            return false;
        }
        offset = end;
    }
    true
}

/// Replace lower records masked by a mounted child in place. Keeping the
/// lower record's name, reclen, and next cookie preserves enumeration order
/// and avoids a duplicate mount entry at the end of the directory stream.
fn overlay_mounted_dirent_records(
    buf: &mut [u8],
    byte_len: usize,
    mounted_children: &[(String, Arc<Dentry>)],
    shadowed: &mut [bool],
) {
    let mut offset = 0usize;
    while offset < byte_len {
        let reclen = u16::from_ne_bytes([buf[offset + 16], buf[offset + 17]]) as usize;
        let end = offset + reclen;
        let name_bytes = &buf[offset + 19..end];
        let name_len = name_bytes
            .iter()
            .position(|byte| *byte == 0)
            .expect("validated dirent is missing NUL");

        if let Some(index) = mounted_children
            .iter()
            .position(|(name, _)| name.as_bytes() == &name_bytes[..name_len])
        {
            let stat = mounted_children[index].1.inode.get_stat();
            buf[offset..offset + 8].copy_from_slice(&stat.ino.to_ne_bytes());
            buf[offset + 18] = dirent_type_from_mode(stat.mode);
            shadowed[index] = true;
        }
        offset = end;
    }
}

impl OSInode {
    pub fn new(readable: bool, writable: bool, append: bool, dentry: Arc<Dentry>) -> Self {
        Self {
            readable,
            writable,
            append,
            inner: Mutex::new(OSInodeInner {
                offset: 0,
                dirent_overlay: None,
            }),
            dentry,
        }
    }
    pub fn inode(&self) -> &Arc<dyn VfsInode> {
        &self.dentry.inode
    }
    pub fn get_dentry(&self) -> Arc<Dentry> {
        self.dentry.clone()
    }
}

impl File for OSInode {

    fn readable(&self) -> bool {
        self.readable
    }
    fn writable(&self) -> bool {
        self.writable
    }

    fn read(&self, buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        let mut inner = self.inner.lock();
        let offset = inner.offset;
        let read_len = self.read_at(offset, buf)?;
        inner.offset += read_len;
        Ok(read_len)
    }

    fn write(&self, buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        let mut inner = self.inner.lock();
        // O_APPEND 要求每次 write 都从当时的文件末尾开始，而不是只在 open
        // 时设置一次偏移；这样多个追加写入者也不会沿用过期偏移。
        let offset = if self.append {
            self.inode().get_size()
        } else {
            inner.offset
        };
        let write_len = self.write_at(offset, buf)?;
        if write_len != 0 {
            inner.offset = offset + write_len;
        }
        Ok(write_len)
    }

    fn read_at(&self, offset: usize, mut buf: UserBuffer) -> Result<usize, Errno> {
        let inode = self.inode();
        if inode.get_stat().mode & 0o170000 == 0o040000 {
            return Err(Errno::EISDIR);
        }
        offset.checked_add(buf.len()).ok_or(Errno::EINVAL)?;
        let mut total = 0;
        for slice in buf.segments_mut() {
            let n = match inode.read_at(offset + total, slice) {
                Ok(n) => n,
                Err(err) if total == 0 => return Err(err),
                Err(_) => break,
            };
            total += n;
            if n < slice.len() {
                break;
            }
        }
        Ok(total)
    }

    fn read_kernel_at(&self, offset: usize, buf: &mut [u8]) -> Result<usize, Errno> {
        offset.checked_add(buf.len()).ok_or(Errno::EINVAL)?;
        self.inode().read_at(offset, buf)
    }

    fn write_at(&self, offset: usize, buf: UserBuffer) -> Result<usize, Errno> {
        let inode = self.inode();
        offset.checked_add(buf.len()).ok_or(Errno::EINVAL)?;
        let mut total = 0;
        for slice in buf.segments() {
            let n = match inode.write_at(offset + total, slice) {
                Ok(n) => n,
                Err(err) if total == 0 => return Err(err),
                Err(_) => break,
            };
            total += n;
            if n < slice.len() {
                break;
            }
        }
        Ok(total)
    }

    fn get_stat(&self) -> super::Stat {
        self.inode().get_stat()
    }

    fn getdents(&self, buf: &mut [u8]) -> isize {
        let mut inner = self.inner.lock();
        let OSInodeInner {
            offset,
            dirent_overlay,
        } = &mut *inner;
        if dirent_overlay.is_none() {
            // A mount-table snapshot is enough for one opened directory. Do
            // not hold this namespace lock while lower getdents may perform
            // storage I/O.
            let mounted_children = {
                let _namespace_guard = self.dentry.namespace_lock.lock();
                self.dentry.mounted_children_with_names_snapshot()
            };
            *dirent_overlay = Some(DirentOverlayCursor::new(mounted_children));
        }

        let overlay = dirent_overlay
            .as_mut()
            .expect("directory overlay cursor was just initialized");

        let mut buf_offset = 0usize;
        if !overlay.lower_done {
            // Do not publish a new lower cursor until the packed result is
            // fully validated. A malformed lower implementation cannot make
            // us silently skip records on the next call.
            let mut next_offset = *offset;
            let read_bytes = match self.inode().getdents(&mut next_offset, buf) {
                Ok(n) => n,
                Err(err) => return err.as_isize(),
            };
            if !validate_dirent_records(buf, read_bytes) {
                return crate::syscall::errno::Errno::EIO.as_isize();
            }

            if read_bytes != 0 {
                overlay_mounted_dirent_records(
                    buf,
                    read_bytes,
                    &overlay.mounted_children,
                    &mut overlay.shadowed,
                );
                *offset = next_offset;
                buf_offset = read_bytes;

                // Ext4 exposes a byte-size end marker. Zero-size virtual
                // directories use opaque entry-index cookies, so only a
                // following zero-byte read confirms their lower EOF.
                let lower_size = self.inode().get_size();
                if lower_size == 0 || next_offset < lower_size {
                    return buf_offset as isize;
                }
                overlay.lower_done = true;
            } else {
                let lower_size = self.inode().get_size();
                // A zero-sized userspace buffer can make ext4 return zero
                // without advancing. It is not lower EOF and must not expose
                // mounts ahead of lower entries.
                if lower_size != 0 && next_offset < lower_size && next_offset == *offset {
                    return 0;
                }
                *offset = next_offset;
                overlay.lower_done = true;
            }
        }

        let lower_size = self.inode().get_size();
        while overlay.mounted_offset < overlay.mounted_children.len() {
            let mount_index = overlay.mounted_offset;
            if overlay.shadowed[mount_index] {
                overlay.mounted_offset += 1;
                continue;
            }

            let (name, child) = &overlay.mounted_children[mount_index];
            let stat = child.inode.get_stat();
            let next_offset = lower_size.saturating_add(mount_index).saturating_add(1) as i64;
            let Some(written) = append_dirent_record(
                buf,
                buf_offset,
                stat.ino,
                next_offset,
                dirent_type_from_mode(stat.mode),
                name,
            ) else {
                break;
            };
            buf_offset += written;
            overlay.mounted_offset += 1;
        }

        if buf_offset == 0 && overlay.mounted_offset < overlay.mounted_children.len() {
            crate::syscall::errno::Errno::EINVAL.as_isize()
        } else {
            buf_offset as isize
        }
    }

    fn get_dentry(&self) -> Option<Arc<super::Dentry>> {
        Some(self.dentry.clone())
    }

    fn set_time(&self, atime: &TimeSpec, mtime: &TimeSpec) -> Result<(), Errno> {
        self.inode().set_time(atime, mtime)
    }

    fn get_perm(&self) -> crate::auth::PermStat {
        self.inode().get_perm()
    }

    fn set_perm(&self, perm: PermStat) -> Result<(), Errno> {
        self.inode().set_perm(perm)
    }

    fn lseek(&self, offset: isize, whence: i32) -> isize {
        const SEEK_SET: i32 = 0; // 从文件开头算起
        const SEEK_CUR: i32 = 1; // 从当前位置算起
        const SEEK_END: i32 = 2; // 从文件末尾算起

        let mut inner = self.inner.lock();

        let current_offset = inner.offset as isize;

        // 2. 根据 whence 计算新的偏移量
        let new_offset = match whence {
            SEEK_SET => offset,
            SEEK_CUR => current_offset + offset,
            SEEK_END => {
                let file_size = self.inode().get_size() as isize;
                file_size + offset
            }
            _ => return -22, // EINVAL (Invalid argument) whence 参数不合法
        };

        // 3. 偏移量不能移动到文件头部之前（不能是负数）
        if new_offset < 0 {
            return -22; // EINVAL
        }

        let is_dir = (self.inode().get_stat().mode & 0o170000) == 0o040000;
        let has_mount_overlay = inner
            .dirent_overlay
            .as_ref()
            .is_some_and(|overlay| !overlay.mounted_children.is_empty())
            || !self.dentry.mounted_children.lock().is_empty();
        if is_dir && has_mount_overlay && new_offset != 0 {
            // Native directory cookies and the appended mount-only records
            // belong to different cursor domains.  Rewind is exact; accepting
            // other seeks would either duplicate a shadowed mount or skip it.
            return crate::syscall::errno::Errno::EINVAL.as_isize();
        }

        // 4. 更新 inode 内部的偏移量
        inner.offset = new_offset as usize;
        // Directory offsets from the lower filesystem and synthesized mount
        // records form one stream. Any seek starts a fresh snapshot; this is
        // fully reliable for SEEK_SET(0), while arbitrary seekdir-style
        // cookies remain unsupported by the current VFS interface.
        inner.dirent_overlay = None;

        // 5. 成功返回新的偏移量
        new_offset as isize
    }

    fn get_shared_page(&self, page_offset: usize) -> Result<Arc<crate::fs::PageCache>, Errno> {
        // 转发给底层的具体文件系统 Inode
        self.inode().get_shared_page(page_offset)
    }

    fn get_file_page(&self, page_offset: usize) -> Result<Option<Arc<crate::fs::PageCache>>, Errno> {
        self.inode().get_file_page(page_offset)
    }

    fn truncate(&self, len: usize) -> Result<(), Errno> {
        self.inode().truncate(len)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

bitflags! {
    ///  The flags argument to the open() system call is constructed by ORing together zero or more of the following values:
    pub struct OpenFlags: u32 {
        /// readyonly
        const RDONLY = 0;
        /// writeonly
        const WRONLY = 1 << 0;
        /// read and write
        const RDWR = 1 << 1;
        /// create new file
        const CREATE = 1 << 6;
        /// append each write at the current end of file
        const APPEND = 1 << 10;

        /// truncate file size to 0
        const TRUNC = 1 << 9;
        /// 非阻塞模式 (O_NONBLOCK)
        const NONBLOCK = 1 << 11;
        /// 用于mkdir中，open二次确认是否新建的文件是目录类型
        const DIRECTORY = 1 << 16;
        /// 不追踪符号链接
        const NOFOLLOW = 1 << 17;
    }
}
impl OpenFlags {
    /// Do not check validity for simplicity
    /// Return (readable, writable)
    pub fn read_write(&self) -> (bool, bool) {
        if self.is_empty() {
            (true, false)
        } else if self.contains(Self::WRONLY) {
            (false, true)
        } else {
            (true, true)
        }
    }
    pub fn should_create(&self) -> bool {
        self.contains(Self::CREATE)
    }
    pub fn should_be_directory(&self) -> bool {
        self.contains(Self::DIRECTORY)
    }
    pub fn is_nofollow(&self) -> bool {
        self.contains(Self::NOFOLLOW)
    }
}
pub fn open_file(
    base: Arc<Dentry>,
    path: &str,
    flags: OpenFlags,
    mode: u32,
) -> Result<Arc<OSInode>, Errno> {
    warn!(
        "VFS: pid{} open_file - path='{}', flags={:?},cwd={}",
        current_task().unwrap().getpid(),
        path,
        flags,
        base.name()
    );
    let start_node = if path.starts_with('/') {
        ROOT_DENTRY.clone() // 绝对路径，从根开始
    } else {
        base // 相对路径，从 base 开始
    };

    let target_dentry = match start_node.find_tree(path, !flags.is_nofollow()) {
        Ok(dentry) => dentry,
        Err(Errno::ENOENT) if flags.should_create() => {
            let parent = start_node.find_tree(&parent_path(path), true)?;
            create_file_in_dentry(&parent, file_name(path), mode)?
        }
        Err(err) => return Err(err),
    };
    let (readable, writable) = flags.read_write();
    Ok(Arc::new(OSInode::new(
        readable,
        writable,
        flags.contains(OpenFlags::APPEND),
        target_dentry,
    )))
}

pub fn make_dir(start: &Arc<Dentry>, path: &str, mode: u32) -> Result<(), Errno> {
    let parent = start.find_tree(&parent_path(path), true)?;
    create_dir_in_dentry(&parent, file_name(path), mode)?;
    Ok(())
}

/// List all apps in the root directory
pub fn list_apps() {
    println!("/**** APPS ****");
    let mut buf = [0u8; 4096];
    let mut file_offset = 0;
    if let Ok(len) = ROOT_DENTRY.inode.getdents(&mut file_offset, &mut buf) {
        let mut offset = 0;
        while offset < len {
            let entry = unsafe { &*(buf[offset..].as_ptr() as *const super::DirEntry) };
            if entry.d_reclen == 0 {
                break;
            }

            let name_len = entry.d_name.iter().position(|&c| c == 0).unwrap_or(256);
            let name = core::str::from_utf8(&entry.d_name[..name_len]).unwrap_or("");
            println!("{}", name);

            offset += entry.d_reclen as usize;
        }
    }
    println!("**************/");
}
