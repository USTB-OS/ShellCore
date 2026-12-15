use super::namespace::{create_dir_in_dentry, create_file_in_dentry};
use super::File;
use super::VfsInode;
use super::{directory_stream::DirectoryStream, Dentry, ROOT_DENTRY};
use crate::mm::UserBuffer;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;
use bitflags::*;
use spin::Mutex;

pub struct OSInode {
    readable: bool,
    writable: bool,
    inner: Mutex<OSInodeInner>,
    pub dentry: Arc<Dentry>,
}

struct OSInodeInner {
    offset: usize, //记录当前文件的读写偏移量，read/write系统调用会更新这个偏移量
    directory: DirectoryStream,
}

impl OSInode {
    pub fn new(readable: bool, writable: bool, dentry: Arc<Dentry>) -> Self {
        Self {
            readable,
            writable,
            inner: Mutex::new(OSInodeInner {
                offset: 0,
                directory: DirectoryStream::default(),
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

    fn write(&self, buf: UserBuffer, flags: OpenFlags) -> Result<usize, Errno> {
        let mut inner = self.inner.lock();
        // O_APPEND 要求每次 write 都从当时的文件末尾开始，而不是只在 open
        // 时设置一次偏移；这样多个追加写入者也不会沿用过期偏移。
        let offset = if flags.contains(OpenFlags::APPEND) {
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

    fn getdents(&self, buf: &mut [u8]) -> Result<usize, Errno> {
        let mut inner = self.inner.lock();
        let OSInodeInner { offset, directory } = &mut *inner;
        directory.read(&self.dentry, offset, buf)
    }

    fn get_dentry(&self) -> Option<Arc<super::Dentry>> {
        Some(self.dentry.clone())
    }

    fn lseek(&self, offset: isize, whence: i32) -> Result<usize, Errno> {
        const SEEK_SET: i32 = 0; // 从文件开头算起
        const SEEK_CUR: i32 = 1; // 从当前位置算起
        const SEEK_END: i32 = 2; // 从文件末尾算起

        let mut inner = self.inner.lock();

        let base = match whence {
            SEEK_SET => 0,
            SEEK_CUR => inner.offset,
            SEEK_END => self.inode().get_size(),
            _ => return Err(Errno::EINVAL),
        };
        let new_offset = base.checked_add_signed(offset).ok_or(Errno::EINVAL)?;
        if new_offset > isize::MAX as usize {
            return Err(Errno::EOVERFLOW);
        }

        inner.directory.seek(&self.dentry, new_offset)?;
        inner.offset = new_offset;
        Ok(new_offset)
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
        (
            !self.contains(Self::WRONLY),
            self.intersects(Self::WRONLY | Self::RDWR),
        )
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
    use super::path::Lookup;
    let target_dentry = match base.walk(path, !flags.is_nofollow())? {
        Lookup::Found(entry) => entry,
        Lookup::Missing(parent, name) if flags.should_create() => {
            create_file_in_dentry(&parent, name, mode)?
        }
        Lookup::Missing(..) => return Err(Errno::ENOENT),
    };
    let (readable, writable) = flags.read_write();
    Ok(Arc::new(OSInode::new(readable, writable, target_dentry)))
}

pub fn make_dir(start: &Arc<Dentry>, path: &str, mode: u32) -> Result<(), Errno> {
    let (parent, name) = start.resolve_parent(path)?;
    create_dir_in_dentry(&parent, name, mode)?;
    Ok(())
}

/// List all apps in the root directory
pub fn list_apps() {
    println!("/**** APPS ****");
    let mut buf = [0u8; 4096];
    let mut file_offset = 0;
    if let Ok(len) = ROOT_DENTRY.inode.getdents(&mut file_offset, &mut buf) {
        let mut data = buf.get(..len).unwrap_or_default();
        while let Some(entry) = super::dir_entry::DirEntry::parse(data) {
            println!("{}", core::str::from_utf8(entry.name).unwrap_or(""));
            data = &data[entry.len..];
        }
    }
    println!("**************/");
}
