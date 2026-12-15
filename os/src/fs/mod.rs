//! File trait & inode(dir, file, pipe, stdin, stdout)

mod vfs;
pub use vfs::{InodeDirectory, InodeMetadata, InodePages, VfsInode};

mod inode;
mod fifo;
mod pipe;
mod stdio;
mod dir_entry;
mod file_tree;
mod procfs;
mod devfs;
mod userpagefault;
mod ino;

pub mod memfd;
pub use crate::drivers::block::cache::{sync_shared_page_cache, PageCache, SHARED_PAGE_CACHE_MANAGER};
use alloc::vec::{self, Vec};
pub use memfd::*;
pub mod tmpfs;
pub use tmpfs::{set_up_env_final, setup_oscomp_env};
pub use tmpfs::{TmpfsFileInode, TmpfsDirInode};
pub use procfs::mount_procfs;
pub use dir_entry::DirEntry;
pub use file_tree::{ROOT_DENTRY, parent_path, file_name, create_file_in_dentry};
pub use file_tree::{Dentry};
pub use fifo::{create_fifo_in_dentry, is_fifo_mode, open_fifo_file, S_IFIFO, S_IFMT};
pub use userpagefault::UserPageFaultInfo;
pub use crate::timer::TimeSpec;
pub use ino::get_next_ino;
use crate::mm::UserBuffer;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;
use alloc::string::String;
use core::any::Any;
pub mod epoll; 
pub use epoll::{EpollFile, EpollEvent}; 
use crate::auth::PermStat;
use crate::sync::{MPSafeCell, WaitQueue};

/// trait File for all file types
pub trait File: Send + Sync {
    /// 打开方式是否允许读，与当前有无数据无关。
    fn readable(&self) -> bool;
    /// 打开方式是否允许写，与当前有无缓冲空间无关。
    fn writable(&self) -> bool;
    /// 顺序读写。已传输部分数据时返回实际字节数，未取得进展时才返回错误。
    /// 非阻塞操作暂时无法完成时返回 EAGAIN，读到文件末尾返回 Ok(0)。
    fn read(&self, _buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        Err(Errno::EINVAL)
    }
    fn write(&self, _buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        Err(Errno::EINVAL)
    }

    /// 定位读写不改变共享文件偏移。流式文件默认不支持定位。
    fn read_at(&self, _offset: usize, _buf: UserBuffer) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    fn write_at(&self, _offset: usize, _buf: UserBuffer) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    /// 加载可执行文件时，直接读入内核缓冲区。
    fn read_kernel_at(&self, _offset: usize, _buf: &mut [u8]) -> Result<usize, Errno> {
        Err(Errno::ESPIPE)
    }
    /// 获取文件权限信息
    fn get_perm(&self) -> PermStat;
    fn set_perm(&self, _perm: PermStat) -> Result<(), Errno> {
        Err(Errno::EOPNOTSUPP)
    }
    /// get the stat of the file
    fn get_stat(&self) -> Stat;
    /// 获取目录下的所有目录项
    fn getdents(&self, _buf: &mut [u8]) -> isize;
    /// 获取文件的 Dentry
    fn get_dentry(&self) -> Option<Arc<Dentry>> { None }
    fn lseek(&self, _offset: isize, _whence: i32) -> isize {
        Errno::ESPIPE.as_isize()
    }
    /// 获取文件的打开标志（如 O_NONBLOCK 等）
    fn get_flags(&self) -> OpenFlags {
        OpenFlags::empty() 
    }
    /// 设置文件的打开标志
    fn set_flags(&self, _flags: OpenFlags) -> bool {
        false // 默认不支持修改
    }
    /// 主要供管道使用，是否可以读取数据
    fn ready_to_read(&self) -> bool {
        self.readable() // 默认实现为权限可读
    }
    /// 主要供管道使用，是否可以写入数据
    fn ready_to_write(&self) -> bool {
        self.writable() // 默认实现为权限可写
    }
    /// Exceptional readiness reported by poll-family interfaces.  HUP/ERR
    /// are delivered even when the caller did not include them in events.
    fn poll_hangup(&self) -> bool {
        false
    }
    fn poll_error(&self) -> bool {
        false
    }
    /// 按监听事件返回等待队列。普通文件无需等待。
    fn poll_wait_queues(&self, _interests: u32) -> alloc::vec::Vec<Arc<MPSafeCell<WaitQueue>>> {
        alloc::vec::Vec::new()
    }
    fn as_any(&self) -> &dyn Any {
        unimplemented!("as_any not implemented for this file type")
    }
    fn set_time(&self, _atime: &TimeSpec, _mtime: &TimeSpec) -> Result<(), Errno> {
        Err(Errno::EOPNOTSUPP)
    }
    fn truncate(&self, _len: usize) -> Result<(), Errno> {
        Err(Errno::EINVAL)
    }
    fn get_shared_page(&self, _page: usize) -> Result<Arc<PageCache>, Errno> {
        Err(Errno::ENODEV)
    }
    fn get_file_page(&self, _page: usize) -> Result<Option<Arc<PageCache>>, Errno> {
        Err(Errno::ENODEV)
    }
    /// ioctl 设备控制，默认返回 ENOTTY（不支持的 ioctl 请求）
    fn ioctl(&self, _request: u32, _argp: usize, _mm: &crate::mm::MemorySet) -> isize {
        Errno::ENOTTY.as_isize()
    }
}

/// 文件状态结构体 (musl riscv64 `struct stat` ABI)
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct Stat {
    /// ID of device containing file
    pub dev: u64,
    /// inode number
    pub ino: u64,
    /// file type and mode
    pub mode: u32,
    /// number of hard links
    pub nlink: u32,
    /// user ID of owner
    pub uid: u32,
    /// group ID of owner
    pub gid: u32,
    /// device ID (if special file)
    pub rdev: u64,
    /// padding
    pub __pad: u64,
    /// total size, in bytes
    pub size: i64,
    /// blocksize for filesystem I/O
    pub blksize: i32,
    /// padding
    pub __pad2: i32,
    /// number of 512B blocks allocated
    pub blocks: i64,
    /// time of last access
    pub atime_sec: i64,
    /// time of last access (nanoseconds)
    pub atime_nsec: i64,
    /// time of last modification
    pub mtime_sec: i64,
    /// time of last modification (nanoseconds)
    pub mtime_nsec: i64,
    /// time of last status change
    pub ctime_sec: i64,
    /// time of last status change (nanoseconds)
    pub ctime_nsec: i64,
    /// padding (musl: unsigned __unused[2] = 8 bytes)
    pub __unused: [u32; 2],
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct Statx {
    pub stx_mask: u32,
    pub stx_blksize: u32,
    pub stx_attributes: u64,
    pub stx_nlink: u32,
    pub stx_uid: u32,
    pub stx_gid: u32,
    pub stx_mode: u16,  // 注意：statx 中 mode 是 u16
    pub __spare0: [u16; 1],
    pub stx_ino: u64,
    pub stx_size: u64,
    pub stx_blocks: u64,
    pub stx_attributes_mask: u64,
    pub stx_atime: StatxTimestamp,
    pub stx_btime: StatxTimestamp,
    pub stx_ctime: StatxTimestamp,
    pub stx_mtime: StatxTimestamp,
    pub stx_rdev_major: u32,
    pub stx_rdev_minor: u32,
    pub stx_dev_major: u32,
    pub stx_dev_minor: u32,
    pub __spare2: [u64; 14],
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Default, Clone, Copy)]
pub struct StatxTimestamp {
    pub tv_sec: i64,
    pub tv_nsec: u32,
    pub __reserved: i32,
}

/// POSIX 文件记录锁（fcntl F_SETLK/F_SETLKW/F_GETLK 使用）
#[derive(Debug, Clone, Copy)]
pub struct FileLock {
    /// 锁持有者（POSIX 锁按进程归并）
    pub owner_pid: usize,
    /// 0 = F_RDLCK, 1 = F_WRLCK, 2 = F_UNLCK
    pub lock_type: i16,
    /// 锁区间起点（绝对偏移）
    pub start: i64,
    /// 锁区间长度；0 表示锁到文件末尾
    pub len: i64,
    /// true 表示来自 flock()（与 fd 绑定，仅整个文件锁）
    pub is_flock: bool,
}

impl FileLock {
    pub fn end(&self) -> i64 {
        if self.len == 0 {
            i64::MAX
        } else {
            self.start.saturating_add(self.len)
        }
    }
}

/// 判断两个区间是否重叠（len==0 表示延伸到 EOF）
pub fn lock_ranges_overlap(a_start: i64, a_len: i64, b_start: i64, b_len: i64) -> bool {
    let a_end = if a_len == 0 { i64::MAX } else { a_start.saturating_add(a_len) };
    let b_end = if b_len == 0 { i64::MAX } else { b_start.saturating_add(b_len) };
    a_start < b_end && b_start < a_end
}

/// 读锁与读锁不冲突，其余情况（含写锁）冲突
pub fn file_locks_conflict(a: &FileLock, b_type: i16, b_start: i64, b_len: i64) -> bool {
    (a.lock_type == 1 || b_type == 1) && lock_ranges_overlap(a.start, a.len, b_start, b_len)
}

pub const UTIME_NOW: usize = 0x3fffffff;
pub const UTIME_OMIT: usize = 0x3ffffffe;

bitflags! {
    /// The mode of a inode
    /// whether a directory or a file
    pub struct StatMode: u32 {
        /// null
        const NULL  = 0;
        /// directory
        const DIR   = 0o040000;
        /// ordinary regular file
        const FILE  = 0o100000;
        // symbolic link (S_IFLNK)  
        const SYMLINK = 0o120000;
    }
}

pub use inode::{list_apps, OpenFlags, open_file, make_dir, OSInode};
pub use pipe::{make_pipe, Pipe};
pub use stdio::{Stdin, Stdout, Stderr};



pub fn init_test_env() {
    println!("[VFS] Mounting true Tmpfs directories in memory...");
    ROOT_DENTRY.mount_child(String::from("tmp"), Arc::new(TmpfsDirInode::new(0o777)));
    ROOT_DENTRY.mount_child(String::from("var"), Arc::new(TmpfsDirInode::new(0o777)));
}

const MAX_SYMLINK_DEPTH: usize = 8; // 地雷1：防止无限递归导致内核栈溢出

pub fn stat_to_statx(stat: Stat) -> Statx {
    Statx {
        stx_mask: 0,
        stx_blksize: stat.blksize as u32,
        stx_attributes: 0,
        stx_nlink: stat.nlink,
        stx_uid: stat.uid,
        stx_gid: stat.gid,
        stx_mode: stat.mode as u16,
        __spare0: [0; 1],
        stx_ino: stat.ino,
        stx_size: stat.size as u64,
        stx_blocks: stat.blocks as u64,
        stx_attributes_mask: 0,
        stx_atime: StatxTimestamp {
            tv_sec: stat.atime_sec,
            tv_nsec: stat.atime_nsec as u32,
            __reserved: 0,
        },
        stx_btime: StatxTimestamp {
            tv_sec: 0,
            tv_nsec: 0,
            __reserved: 0,
        },
        stx_ctime: StatxTimestamp {
            tv_sec: stat.ctime_sec,
            tv_nsec: stat.ctime_nsec as u32,
            __reserved: 0,
        },
        stx_mtime: StatxTimestamp {
            tv_sec: stat.mtime_sec,
            tv_nsec: stat.mtime_nsec as u32,
            __reserved: 0,
        },
        stx_rdev_major: 0,
        stx_rdev_minor: 0,
        stx_dev_major: 0,
        stx_dev_minor: 0,
        __spare2: [0; 14],
    }
}

/*
pub struct DummySocket;

// 严格遵循你提供的 File Trait 签名
impl File for DummySocket {
    fn readable(&self) -> bool { true }
    fn writable(&self) -> bool { true }

    // 核心：返回包含 Socket 标志 (S_IFSOCK = 0o140000) 的状态
    fn get_stat(&self) -> Stat {
        Stat {
            dev: 0, ino: 9999, 
            mode: 0o140777, // S_IFSOCK 标志，告诉测试框架我是个 Socket
            nlink: 1, 
            uid: 0, gid: 0, 
            rdev: 0, __pad: 0, 
            size: 0, blksize: 512, __pad2: 0, blocks: 0,
            atime_sec: 0, atime_nsec: 0,
            mtime_sec: 0, mtime_nsec: 0,
            ctime_sec: 0, ctime_nsec: 0,
            __unused: [0; 2], // 严格对应你定义的 [u32; 1]
        }
    }

    // 你定义的 File Trait 要求实现 getdents
    fn getdents(&self, _buf: &mut [u8]) -> isize { 
        -1 // 非目录返回 -1
    }

    // 可选：实现 get_dentry（你的 trait 里有默认实现返回 None，这里显式写明也可以）
    fn get_dentry(&self) -> Option<Arc<Dentry>> { 
        None 
    }
}
     */
