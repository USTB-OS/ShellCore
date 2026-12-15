//! File and filesystem-related syscalls

mod accessat;
mod chdir;
mod chroot;
mod close;
mod copy_file_range;
mod dup3;
mod dup;
mod faccessat2;
mod fadvise64;
mod fallocate;
mod fchdir;
mod fchmod;
mod fchmodat;
mod fchown;
mod fchownat;
mod fcntl;
mod fdatasync;
mod flock;
mod fremovexattr;
mod fstat;
mod fstatat;
mod fstatfs;
mod fsync;
mod ftruncate;
mod getcwd;
mod getdents;
mod ioctl;
mod linkat;
mod lseek;
mod memfd_create;
mod mkdir;
mod mknod;
mod mount;
mod openat;
mod pipe;
mod pread64;
mod pwrite64;
mod read;
mod readlinkat;
mod readv;
mod renameat2;
mod sendfile;
mod splice;
mod statfs;
mod statx;
mod symlinkat;
mod sync;
mod umask;
mod umount;
mod unlinkat;
mod userfaultfd;
mod utimensat;
mod vhangup;
mod vmsplice;
mod write;
mod writev;

pub use accessat::sys_accessat;
pub use chdir::sys_chdir;
pub use chroot::sys_chroot;
pub use close::sys_close;
pub use copy_file_range::sys_copy_file_range;
pub use dup3::sys_dup3;
pub use dup::sys_dup;
pub use faccessat2::sys_faccessat2;
pub use fadvise64::sys_fadvise64;
pub use fallocate::sys_fallocate;
pub use fchdir::sys_fchdir;
pub use fchmod::sys_fchmod;
pub use fchmodat::sys_fchmodat;
pub use fchown::sys_fchown;
pub use fchownat::sys_fchownat;
pub use fcntl::sys_fcntl;
pub use fdatasync::sys_fdatasync;
pub use flock::sys_flock;
pub use fremovexattr::sys_fremovexattr;
pub use fstat::sys_fstat;
pub use fstatat::sys_fstatat;
pub use fstatfs::sys_fstatfs;
pub use fsync::sys_fsync;
pub use ftruncate::sys_ftruncate;
pub use getcwd::sys_getcwd;
pub use getdents::sys_getdents;
pub use ioctl::sys_ioctl;
pub use linkat::sys_linkat;
pub use lseek::sys_lseek;
pub use memfd_create::sys_memfd_create;
pub use mkdir::sys_mkdir;
pub use mknod::sys_mknod;
pub use mount::sys_mount;
pub use openat::sys_openat;
pub use pipe::sys_pipe;
pub use pread64::sys_pread64;
pub use pwrite64::sys_pwrite64;
pub use read::sys_read;
pub use readlinkat::sys_readlinkat;
pub use readv::sys_readv;
pub use renameat2::sys_renameat2;
pub use sendfile::sys_sendfile;
pub use splice::sys_splice;
pub use statfs::sys_statfs;
pub use statx::sys_statx;
pub use symlinkat::sys_symlinkat;
pub use sync::sys_sync;
pub use umask::sys_umask;
pub use umount::sys_umount;
pub use unlinkat::sys_unlinkat;
pub use userfaultfd::sys_userfaultfd;
pub use utimensat::sys_utimensat;
pub use vhangup::sys_vhangup;
pub use vmsplice::sys_vmsplice;
pub use write::sys_write;
pub use writev::sys_writev;

pub(crate) mod path;
use path::{lookup_at, parent_at, path_base, read_path};
use crate::auth::FileMode;
use crate::fs::{
    create_fifo_in_dentry, create_file_in_dentry, is_fifo_mode, make_dir, make_pipe,
    open_fifo_file, open_file, Dentry, File, OpenFlags, Stat, Statx,
    UserPageFaultInfo, ROOT_DENTRY, S_IFMT,
};
use crate::syscall::USER_STRING_MAX_LEN;
use crate::mm::{
    pin_user_readable, pin_user_writable, read_user, read_user_string, write_user, PageSize,
    UserBuffer, UserCStringError,
};
use crate::process::current_user_mm;
use crate::process::FdFlags;
use crate::syscall::OSInode;
use crate::syscall::TmpfsFileInode;
// 记录格式：ino (inode编号) -> (atime_sec, atime_nsec, mtime_sec, mtime_nsec)
static TIME_CACHE: spin::Mutex<alloc::collections::BTreeMap<u64, (i64, i64, i64, i64)>> = spin::Mutex::new(alloc::collections::BTreeMap::new());

use crate::task::current_task;
use crate::PAGE_SIZE;
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::{task, vec};

use alloc::string::String;

const F_DUPFD: usize = 0;
const F_GETFD: usize = 1;
const F_SETFD: usize = 2;
const F_GETFL: usize = 3;
const F_SETFL: usize = 4;
const F_GETLK: usize = 5;
const F_SETLK: usize = 6;
const F_SETLKW: usize = 7;
const F_DUPFD_CLOEXEC: usize = 1030;
const F_GETPIPE_SIZE: usize = 1032;
const FD_CLOEXEC: usize = 1;
const O_NONBLOCK: usize = 0o4000;
const O_NDELAY: usize = O_NONBLOCK;
const O_CLOEXEC: u32 = 0o2000000;

const F_RDLCK: i16 = 0;
const F_WRLCK: i16 = 1;
const F_UNLCK: i16 = 2;
const SEEK_SET: i16 = 0;
const SEEK_CUR: i16 = 1;
const SEEK_END: i16 = 2;

const O_RDONLY: u32 = 0;
const O_WRONLY: u32 = 0o1;
const O_RDWR: u32 = 0o2;

use super::errno::Errno::*;

const AT_REMOVEDIR: usize = 0x200;


/// riscv64 `struct flock` 用户态 ABI：
/// short l_type; short l_whence; off_t l_start; off_t l_len; pid_t l_pid
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
struct Flock {
    l_type: i16,
    l_whence: i16,
    _pad0: u32,
    l_start: i64,
    l_len: i64,
    l_pid: i32,
    _pad1: u32,
}

/// 一次系统调用包含多次 I/O 时，优先返回已经传输的字节数。
fn partial_io(done: usize, err: crate::syscall::errno::Errno) -> isize {
    if done == 0 { err.as_isize() } else { done as isize }
}

fn current_files() -> Arc<crate::sync::MPSafeCell<crate::process::FileDescriptorTable>> {
    current_task()
        .unwrap()
        .files()
}

fn current_nofile_limit() -> usize {
    current_task().unwrap().nofile_limit()
}

fn current_pwd() -> Arc<Dentry> {
    let fs = current_task().unwrap().fs();
    let pwd = fs.exclusive_access().get_pwd();
    pwd
}

fn current_umask() -> u32 {
    let fs = current_task().unwrap().fs();
    let mask = fs.exclusive_access().umask();
    mask
}

fn current_euid() -> u32 {
    let cred = current_task()
        .unwrap()
        .cred();
    let euid = cred.exclusive_access().euid();
    euid
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Clone, Copy)]
pub struct Statfs {
    pub f_type: u64,       // 文件系统类型
    pub f_bsize: u64,      // 最佳传输块大小 (通常 4096)
    pub f_blocks: u64,     // 磁盘总块数
    pub f_bfree: u64,      // 剩余块数
    pub f_bavail: u64,     // 普通用户可用的剩余块数
    pub f_files: u64,      // 总 inode 节点数
    pub f_ffree: u64,      // 剩余 inode 节点数
    pub f_fsid: [u32; 2],  // 文件系统 ID
    pub f_namelen: u64,    // 最大文件名长度
    pub f_frsize: u64,     // 碎片大小
    pub f_flags: u64,      // 挂载标志
    pub f_spare: [u64; 4], // 保留字段
}

fn ensure_fd_slots(files: &mut crate::process::FileDescriptorTable, target_len: usize) -> bool {
    files.ensure_slots(target_len, current_nofile_limit())
}

const AT_FDCWD: isize = -100;

#[derive(zerocopy::FromBytes)]
#[repr(C)]
pub struct IoVec {
    pub base: usize, // 指针
    pub len: usize,  // 区域长度
}

/// POSIX 记录锁：fcntl(F_GETLK/F_SETLK/F_SETLKW)。
/// 锁表挂在 Dentry 上，同一文件的所有 fd/进程共享；
/// 按 Linux 语义：同进程锁互不冲突，设置时替换同进程重叠区间。
fn posix_file_lock(file: &Arc<dyn File>, cmd: usize, arg: usize) -> isize {
    use crate::fs::{file_locks_conflict, lock_ranges_overlap, FileLock};

    let mm = current_user_mm();
    let Ok(mut req) = read_user::<Flock>(&mm, arg as *const Flock) else {
        return EFAULT.as_isize();
    };
    if !matches!(req.l_type, F_RDLCK | F_WRLCK | F_UNLCK) {
        return EINVAL.as_isize();
    }
    // 无 inode 的文件（管道/设备等）：返回成功，但没有实际锁语义
    let Some(dentry) = file.get_dentry() else {
        return 0;
    };

    // 归一化为绝对区间 [start, start+len)，len==0 表示直到 EOF
    let file_size = file.get_stat().size as i64;
    let base = match req.l_whence {
        SEEK_SET => 0i64,
        // 当前文件偏移未暴露给 File trait，SQLite 只用 SEEK_SET；近似按 0 处理
        SEEK_CUR => 0i64,
        SEEK_END => file_size,
        _ => return EINVAL.as_isize(),
    };
    let mut start = base.saturating_add(req.l_start).max(0);
    let mut len = req.l_len;
    if len < 0 {
        // 负长度表示锁 [start+len, start)
        let new_start = start.saturating_add(len);
        if new_start < 0 {
            return EINVAL.as_isize();
        }
        len = -len;
        start = new_start;
    }
    let pid = current_task().unwrap().getpid();

    match cmd {
        F_GETLK => {
            let mut locks = dentry.file_locks.lock();
            let conflict = locks.iter().find(|l| {
                !l.is_flock && l.owner_pid != pid && file_locks_conflict(l, req.l_type, start, len)
            });
            if let Some(l) = conflict {
                req.l_type = l.lock_type;
                req.l_start = l.start;
                req.l_len = l.len;
                req.l_pid = l.owner_pid as i32;
            } else {
                req.l_type = F_UNLCK;
                req.l_start = 0;
                req.l_len = 0;
                req.l_pid = 0;
            }
            drop(locks);
            if write_user(&mm, arg as *mut Flock, req).is_ok() {
                0
            } else {
                EFAULT.as_isize()
            }
        }
        F_SETLK | F_SETLKW => {
            if req.l_type == F_UNLCK {
                let mut locks = dentry.file_locks.lock();
                locks.retain(|l| {
                    !(!l.is_flock
                        && l.owner_pid == pid
                        && lock_ranges_overlap(l.start, l.len, start, len))
                });
                0
            } else {
                loop {
                    let mut locks = dentry.file_locks.lock();
                    let conflicted = locks.iter().any(|l| {
                        !l.is_flock
                            && l.owner_pid != pid
                            && file_locks_conflict(l, req.l_type, start, len)
                    });
                    if !conflicted {
                        locks.retain(|l| {
                            !(!l.is_flock
                                && l.owner_pid == pid
                                && lock_ranges_overlap(l.start, l.len, start, len))
                        });
                        locks.push(FileLock {
                            owner_pid: pid,
                            lock_type: req.l_type,
                            start,
                            len,
                            is_flock: false,
                        });
                        return 0;
                    }
                    drop(locks);
                    if cmd == F_SETLK {
                        return EAGAIN.as_isize();
                    }
                    // F_SETLKW：让出 CPU 等待；本内核暂无信号唤醒，循环即可
                    crate::process::suspend_current_and_run_next();
                }
            }
        }
        _ => EINVAL.as_isize(),
    }
}

// memfd flags
bitflags::bitflags! {
    pub struct MemfdFlags: u32 {
        const MFD_CLOEXEC       = 0x0001;
        const MFD_ALLOW_SEALING = 0x0002;
        const MFD_HUGETLB       = 0x0004;
        const MFD_NOEXEC_SEAL   = 0x0008;
        const MFD_EXEC          = 0x0010;

        // 巨页大页掩码
        const MFD_HUGE_MASK     = 0x3f << 26;

        // 常见的巨页大小
        const MFD_HUGE_64KB     = 16 << 26;
        const MFD_HUGE_512KB    = 19 << 26;
        const MFD_HUGE_1MB      = 20 << 26;
        const MFD_HUGE_2MB      = 21 << 26;
        const MFD_HUGE_8MB      = 23 << 26;
        const MFD_HUGE_16MB     = 24 << 26;
        const MFD_HUGE_32MB     = 25 << 26;
        const MFD_HUGE_256MB    = 28 << 26;
        const MFD_HUGE_512MB    = 29 << 26;
        const MFD_HUGE_1GB      = 30 << 26;
        const MFD_HUGE_2GB      = 31 << 26;
        const MFD_HUGE_16GB     = 34 << 26;
    }
}

/// Check that a descriptor still names an open file without cloning the file
/// object or holding the descriptor table across any I/O.
fn fd_is_open(fd: usize) -> bool {
    let files = current_files();
    let table = files.exclusive_access();
    table
        .fds
        .get(fd)
        .and_then(|entry| entry.file.as_ref())
        .is_some()
}
