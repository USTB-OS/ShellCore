//! Process management syscalls
//! 进程管理相关系统调用实现
//! 内存管理也暂时放在此处，后续迁移到mm

mod add_key;
mod brk;
mod chroot;
mod clock_adjtime;
mod clock_getres;
mod clock_gettime;
mod clock_nanosleep;
mod clock_settime;
mod clone;
mod clone3;
mod epoll_create1;
mod epoll_ctl;
mod epoll_pwait;
mod epoll_pwait2;
mod epoll_wait;
mod eventfd2;
mod exec;
mod exit;
mod exit_group;
mod fork;
mod ftruncate;
mod futex;
mod get_mempolicy;
mod get_robust_list;
mod get_time;
mod getegid;
mod geteuid;
mod getgid;
mod getpgid;
mod getpid;
mod getppid;
mod getrandom;
mod getresgid;
mod getresuid;
mod getrusage;
mod getsid;
mod gettid;
mod getuid;
mod ioctl;
mod keyctl;
mod kill;
mod membarrier;
mod mlock;
mod mprotect;
mod nanosleep;
mod personality;
mod ppoll;
mod prlimit64;
mod pselect6;
mod renameat2;
mod request_key;
mod resq;
#[cfg(target_arch = "riscv64")]
mod riscv_flush_icache;
#[cfg(target_arch = "riscv64")]
mod riscv_hwprobe;
mod robust_list;
mod rt_sigaction;
mod rt_sigpending;
mod rt_sigreturn;
mod rt_sigsuspend;
mod rt_sigtimedwait;
mod sched_getaffinity;
mod sched_getparam;
mod sched_getscheduler;
mod sched_setaffinity;
mod sched_setparam;
mod sched_setscheduler;
mod set_priority;
mod set_tid_address;
mod seteuid;
mod setfsgid;
mod setfsuid;
mod setgid;
mod setitimer;
mod setpgid;
mod setreuid;
mod setsid;
mod setuid;
mod sigaction;
mod sigaltstack;
mod sigprocmask;
mod sigreturn;
mod spawn;
mod sysinfo;
mod syslog;
mod tgkill;
mod timer_create;
mod timer_delete;
mod timer_settime;
mod times;
mod tkill;
mod umask;
mod uname;
mod unshare;
mod utimensat;
mod vhangup;
mod wait4;
mod waitid;
mod r#yield;

pub use add_key::sys_add_key;
pub use brk::sys_brk;
pub use chroot::sys_chroot;
pub use clock_adjtime::sys_clock_adjtime;
pub use clock_getres::sys_clock_getres;
pub use clock_gettime::sys_clock_gettime;
pub use clock_nanosleep::sys_clock_nanosleep;
pub use clock_settime::sys_clock_settime;
pub use clone::sys_clone;
pub use clone3::sys_clone3;
pub use epoll_create1::sys_epoll_create1;
pub use epoll_ctl::sys_epoll_ctl;
pub use epoll_pwait::sys_epoll_pwait;
pub use epoll_pwait2::sys_epoll_pwait2;
pub use epoll_wait::sys_epoll_wait;
pub use eventfd2::sys_eventfd2;
pub use exec::sys_exec;
pub use exit::sys_exit;
pub use exit_group::sys_exit_group;
pub use fork::sys_fork;
pub use ftruncate::sys_ftruncate;
pub use futex::sys_futex;
pub use get_mempolicy::sys_get_mempolicy;
pub use get_robust_list::sys_get_robust_list;
pub use get_time::sys_get_time;
pub use getegid::sys_getegid;
pub use geteuid::sys_geteuid;
pub use getgid::sys_getgid;
pub use getpgid::sys_getpgid;
pub use getpid::sys_getpid;
pub use getppid::sys_getppid;
pub use getrandom::sys_getrandom;
pub use getresgid::sys_getresgid;
pub use getresuid::sys_getresuid;
pub use getrusage::sys_getrusage;
pub use getsid::sys_getsid;
pub use gettid::sys_gettid;
pub use getuid::sys_getuid;
pub use ioctl::sys_ioctl;
pub use keyctl::sys_keyctl;
pub use kill::sys_kill;
pub use membarrier::sys_membarrier;
pub use mlock::sys_mlock;
pub use mprotect::sys_mprotect;
pub use nanosleep::sys_nanosleep;
pub use personality::sys_personality;
pub use ppoll::sys_ppoll;
pub use prlimit64::sys_prlimit64;
pub use pselect6::sys_pselect6;
pub use renameat2::sys_renameat2;
pub use request_key::sys_request_key;
pub use resq::sys_resq;
#[cfg(target_arch = "riscv64")]
pub use riscv_flush_icache::sys_riscv_flush_icache;
#[cfg(target_arch = "riscv64")]
pub use riscv_hwprobe::sys_riscv_hwprobe;
pub use robust_list::sys_robust_list;
pub use rt_sigaction::sys_rt_sigaction;
pub use rt_sigpending::sys_rt_sigpending;
pub use rt_sigreturn::sys_rt_sigreturn;
pub use rt_sigsuspend::sys_rt_sigsuspend;
pub use rt_sigtimedwait::sys_rt_sigtimedwait;
pub use sched_getaffinity::sys_sched_getaffinity;
pub use sched_getparam::sys_sched_getparam;
pub use sched_getscheduler::sys_sched_getscheduler;
pub use sched_setaffinity::sys_sched_setaffinity;
pub use sched_setparam::sys_sched_setparam;
pub use sched_setscheduler::sys_sched_setscheduler;
pub use set_priority::sys_set_priority;
pub use set_tid_address::sys_set_tid_address;
pub use seteuid::sys_seteuid;
pub use setfsgid::sys_setfsgid;
pub use setfsuid::sys_setfsuid;
pub use setgid::sys_setgid;
pub use setitimer::sys_setitimer;
pub use setpgid::sys_setpgid;
pub use setreuid::sys_setreuid;
pub use setsid::sys_setsid;
pub use setuid::sys_setuid;
pub use sigaction::sys_sigaction;
pub use sigaltstack::sys_sigaltstack;
pub use sigprocmask::sys_sigprocmask;
pub use sigreturn::sys_sigreturn;
pub use spawn::sys_spawn;
pub use sysinfo::sys_sysinfo;
pub use syslog::sys_syslog;
pub use tgkill::sys_tgkill;
pub use timer_create::sys_timer_create;
pub use timer_delete::sys_timer_delete;
pub use timer_settime::sys_timer_settime;
pub use times::sys_times;
pub use tkill::sys_tkill;
pub use umask::sys_umask;
pub use uname::sys_uname;
pub use unshare::sys_unshare;
pub use utimensat::sys_utimensat;
pub use vhangup::sys_vhangup;
pub use wait4::sys_wait4;
pub use waitid::sys_waitid;
pub use r#yield::sys_yield;

use crate::drivers::net::EthernetDevice;
use crate::net::SOCKET_SET;
use crate::process::{
    block_current_and_run_next_if_task, wait4_block_current, waitid_block_current,
};
use core::sync::atomic::{AtomicI32, Ordering};
use core::{panic, result};

use crate::lazy_static;
use crate::syscall::USER_STRING_MAX_LEN;
use crate::mm::{
    prepare_user_write, read_user, read_user_string, write_user, UserCStringError,
};
use crate::net::socket::TcpSocket;
use crate::net::socket::UdpSocket;
use crate::process::scheduler::futex::{
    block_current_on_futex_if, remove_futex_waiter, requeue_futex_waiters,
    retire_futex_wait_queue_by_key_if_unused, retire_futex_wait_queue_if_unused,
    wake_futex_waiters, FUTEX_WAIT_QUEUES,
};
use crate::process::scheduler::runqueue::{
    SCHED_BATCH, SCHED_FIFO, SCHED_IDLE, SCHED_OTHER, SCHED_RR,
};
use crate::process::TaskContext;
use crate::process::{FdFlags, FileDescriptor}; // 引入当前进程获取方法
use crate::sync::{MPSafeCell, WaitQueue};
use crate::syscall::EPOLL_CTL_ADD;
use crate::syscall::EPOLL_CTL_DEL;
use crate::syscall::EPOLL_CTL_MOD;
use crate::{get_hart_id, PAGE_SIZE, USER_APP_MAX_SIZE};
use alloc::collections::btree_map::Values;
use alloc::collections::VecDeque;
use alloc::vec;
use spin::Mutex;

use alloc::collections::BTreeMap;

/// TTY 前台进程组 ID（用于 TIOCGPGRP / TIOCSPGRP）
/// 初始值为 0，表示尚未设置
static TTY_FOREGROUND_PGRP: AtomicI32 = AtomicI32::new(0);

const EPOLLIN: u32 = 0x001;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLLOUT: u32 = 0x004;
const EPOLLONESHOT: u32 = 1 << 30;
const EPOLLET: u32 = 1 << 31;

/// 读取 TTY 前台进程组（0 表示尚未设置）
pub fn tty_foreground_pgrp() -> i32 {
    TTY_FOREGROUND_PGRP.load(Ordering::Relaxed)
}

/// 设置 TTY 前台进程组
pub fn set_tty_foreground_pgrp(pgid: i32) {
    TTY_FOREGROUND_PGRP.store(pgid, Ordering::Relaxed);
}

// 记录格式：ino (inode编号) -> (atime_sec, atime_nsec, mtime_sec, mtime_nsec)
pub static TIME_CACHE: Mutex<BTreeMap<u64, (i64, i64, i64, i64)>> = Mutex::new(BTreeMap::new());
lazy_static! {
    /// 专门用于进程死等信号的全局等待队列
    pub static ref SIGNAL_WAIT_QUEUE: Mutex<WaitQueue> = Mutex::new(WaitQueue::new());
}

pub(crate) fn clear_child_tid_and_wake(mm: &MemorySet, clear_child_tid: usize) {
    if clear_child_tid == 0 {
        return;
    }

    // Clear first. This may populate a lazy anonymous page or resolve COW, but
    // the futex key itself is virtual for private mappings and remains stable.
    if write_user(mm, clear_child_tid as *mut u32, 0u32).is_err() {
        error!(
            "[CLEAR_CHILD_TID] failed to clear va={:#x}",
            clear_child_tid,
        );
        return;
    }

    // Linux's clear_child_tid path issues FUTEX_WAKE without PRIVATE_FLAG.
    // Keep the same key domain as a user FUTEX_WAIT with no private flag.
    let Some(key) = mm.futex_key(VirtAddr::from(clear_child_tid), false) else {
        return;
    };
    let queue = {
        let queues = FUTEX_WAIT_QUEUES.lock();
        queues.get(&key).cloned()
    };
    if let Some(queue) = queue {
        wake_futex_waiters(&queue, 1, u32::MAX);
        retire_futex_wait_queue_if_unused(key, &queue);
    }
}

use super::{errno::Errno::*, normalize_leading_dot_path};
use crate::fs::{open_file, OpenFlags, RenameError};
use crate::process::signal::{SignalAltStack, SS_AUTODISARM, SS_DISABLE};
pub use crate::process::timer::{
    add_posix_timer, delete_posix_timer, get_posix_timer_spec, remove_posix_timer, set_posix_timer,
    ITimerSpec, KernelSigEvent, PosixTimer,
};
pub use crate::{
    fs::*,
    mm::{mmap, MemorySet, PageTable, UserBuffer, VirtAddr},
    process::{
        registry::*,
        task::{
            add_task, current_task, current_user_mm, exit_current_and_run_next,
            suspend_current_and_run_next, SignalAction, SignalFlags, TaskControlBlock, MAX_SIG,
        },
    },
    syscall::errno::Errno,
    timer::*,
};
use alloc::task;
pub use alloc::{
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};

use crate::syscall::epoll::{EpollEvent, EpollFile, EventFile};
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct Termios {
    pub c_iflag: u32,
    pub c_oflag: u32,
    pub c_cflag: u32,
    pub c_lflag: u32,
    pub c_line: u8,
    pub c_cc: [u8; 19], // 控制字符数组
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Clone, Copy)]
pub struct Winsize {
    pub ws_row: u16,    // 行数
    pub ws_col: u16,    // 列数
    pub ws_xpixel: u16, // 像素宽度 (通常不用，填 0)
    pub ws_ypixel: u16, // 像素高度 (通常不用，填 0)
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Clone, Copy)]
pub struct Tms {
    pub tms_utime: usize,  // 用户态时间
    pub tms_stime: usize,  // 内核态时间
    pub tms_cutime: usize, // 子进程用户态时间
    pub tms_cstime: usize, // 子进程内核态时间
}

#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes)]
#[repr(C)]
pub struct UtsName {
    pub sysname: [u8; 65],
    pub nodename: [u8; 65],
    pub release: [u8; 65],
    pub version: [u8; 65],
    pub machine: [u8; 65],
    pub domainname: [u8; 65],
}

// 辅助函数，安全复制并补 0（防御 CVE-2012-0957 内核内存泄露）
fn fill_uts_field(dest: &mut [u8; 65], src: &[u8]) {
    let len = src.len().min(64);
    dest[..len].copy_from_slice(&src[..len]);
    for i in len..65 {
        dest[i] = 0;
    }
}

#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes)]
#[repr(C)]
pub struct PollFd {
    pub fd: i32,      // 监视的文件描述符
    pub events: i16,  // 事件
    pub revents: i16, // 内核返回的实际发生的事件
}

const POLLIN: i16 = 0x001;
const POLLOUT: i16 = 0x004;
const POLLERR: i16 = 0x008;
const POLLNVAL: i16 = 0x020;
const POLLHUP: i16 = 0x0010;

fn process_group_exists_in_session(pgid: usize, sid: usize) -> bool {
    for pid in list_pids() {
        let Some(proc) = get_process(pid) else {
            continue;
        };
        let inner = proc.inner_exclusive_access();
        if inner.sid == sid && inner.pgid == pgid {
            return true;
        }
    }
    false
}

const CLOCK_REALTIME: usize = 0;
const CLOCK_MONOTONIC: usize = 1;
const CLOCK_REALTIME_COARSE: usize = 5;
const CLOCK_MONOTONIC_COARSE: usize = 6;
fn clock_adj_has_invalid_mode_bits(modes: u32) -> bool {
    let allowed = CLOCK_ADJ_ALLOWED_MODES | ADJ_OFFSET_SINGLESHOT | ADJ_OFFSET_SS_READ;
    modes & !allowed != 0
}

fn clock_adj_write_status(old_status: i32, new_status: i32) -> i32 {
    let preserved = old_status & !CLOCK_ADJ_RW_STATUS;
    preserved | (new_status & CLOCK_ADJ_RW_STATUS)
}

fn clock_adj_result_from_status(status: i32) -> isize {
    if status & STA_UNSYNC != 0 {
        TIME_ERROR
    } else {
        TIME_OK
    }
}

fn current_wallclock_ns() -> i64 {
    crate::timer::current_realtime_ns()
}

const TCGETS: u32 = 0x5401;
const TIOCGPGRP: u32 = 0x540F; // 获取前台进程组 ID
const TIOCSPGRP: u32 = 0x5410; // 设置前台进程组 ID
const TIOCGWINSZ: u32 = 0x5413;
const FIONBIO: u32 = 0x5421;
const RTC_RD_TIME: u32 = 0x80247009; // 真实的 RTC 读取指令号
const TIOCSCTTY: u32 = 0x540E; // 设置控制终端
                               //  网络接口相关命令 (Socket IOCTL)
pub const SIOCGIFFLAGS: u32 = 0x8913; // 获取网卡运行状态标志
pub const SIOCGIFADDR: u32 = 0x8915; // 获取网卡当前的 IP 地址
pub const SIOCSIFADDR: u32 = 0x8916; // 设置网卡当前的 IP 地址
pub const SIOC_NET_START: u32 = 0x8900;
pub const SIOC_NET_END: u32 = 0x89FF;
pub const SIOCGIFINDEX: u32 = 0x8933;
pub const SIOCGIFTXQLEN: u32 = 0x8942;
// Loop 设备相关的 ioctl 命令
const LOOP_SET_FD: u32 = 0x4C00; //设置 Loop 设备的后端文件描述符
const LOOP_CLR_FD: u32 = 0x4C01; //清除 Loop 设备的后端文件描述符
const LOOP_SET_STATUS64: u32 = 0x4C04; //设置 Loop 设备的状态（使用 LoopInfo64 结构体）
const LOOP_GET_STATUS64: u32 = 0x4C05; //获取 Loop 设备的状态（使用 LoopInfo64 结构体）
const LOOP_SET_STATUS: u32 = 0x4C02; //设置 Loop 设备的状态
const LOOP_CTL_GET_FREE: u32 = 0x4C82; //获取一个空闲的 Loop 设备编号
const LOOP_SET_BLOCK_SIZE: u32 = 0x4C09;
const LOOP_CONFIGURE: u32 = 0x4C0A;

const BLKGETSIZE64: u32 = 0x80081272; // BLKGETSIZE64

#[derive(zerocopy::IntoBytes, zerocopy::Immutable)]
#[repr(C)]
struct LoopInfo64 {
    lo_device: u64,
    lo_inode: u64,
    lo_rdevice: u64,
    lo_offset: u64,
    lo_sizelimit: u64,
    lo_number: u32,
    lo_encrypt_type: u32,
    lo_encrypt_key_size: u32,
    lo_flags: u32,
    lo_file_name: [u8; 64],
    lo_crypt_name: [u8; 64],
    lo_encrypt_key: [u8; 32],
    lo_init: [u64; 2],
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy, Default)]
pub struct IfReq {
    // 网卡名称
    pub ifr_name: [u8; 16],
    // 联合体数据 (包含了 sockaddr_in 或 flags 等)
    pub ifru_data: [u8; 24],
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug)]
pub struct Sysinfo {
    pub uptime: isize,     // 启动到现在经过的秒数
    pub loads: [usize; 3], // 1, 5, 15 分钟的平均负载
    pub totalram: usize,   // 总的可用内存大小
    pub freeram: usize,    // 还剩多少可用内存
    pub sharedram: usize,  // 共享内存大小
    pub bufferram: usize,  // 缓冲区大小
    pub totalswap: usize,  // 交换空间总大小
    pub freeswap: usize,   // 交换空间剩余大小
    pub procs: u16,        // 当前进程数
    pub pad: u16,          // 结构体对齐填充
    pub _pad_high: u32,
    pub totalhigh: usize,  // 高端内存大小
    pub freehigh: usize,   // 高端内存剩余大小
    pub mem_unit: u32,     // 内存单位（比如 1 表示以 byte 为单位计算）
    pub _pad: u32,         // 补齐到 112 字节
}

// 在当前进程中克隆出一个线程
const CSIGNAL: usize = 0xff;

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
pub struct CloneArgs {
    pub flags: u64,
    pub pidfd: u64,
    pub child_tid: u64,
    pub parent_tid: u64,
    pub exit_signal: u64,
    pub stack: u64,
    pub stack_size: u64,
    pub tls: u64,
    pub set_tid: u64,
    pub set_tid_size: u64,
    pub cgroup: u64,
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
struct CloneArgsV0 {
    flags: u64,
    pidfd: u64,
    child_tid: u64,
    parent_tid: u64,
    exit_signal: u64,
    stack: u64,
    stack_size: u64,
    tls: u64,
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy, Default)]
struct CloneArgsV1 {
    flags: u64,
    pidfd: u64,
    child_tid: u64,
    parent_tid: u64,
    exit_signal: u64,
    stack: u64,
    stack_size: u64,
    tls: u64,
    set_tid: u64,
    set_tid_size: u64,
}

impl From<CloneArgsV0> for CloneArgs {
    fn from(args: CloneArgsV0) -> Self {
        Self {
            flags: args.flags,
            pidfd: args.pidfd,
            child_tid: args.child_tid,
            parent_tid: args.parent_tid,
            exit_signal: args.exit_signal,
            stack: args.stack,
            stack_size: args.stack_size,
            tls: args.tls,
            ..Default::default()
        }
    }
}

impl From<CloneArgsV1> for CloneArgs {
    fn from(args: CloneArgsV1) -> Self {
        Self {
            flags: args.flags,
            pidfd: args.pidfd,
            child_tid: args.child_tid,
            parent_tid: args.parent_tid,
            exit_signal: args.exit_signal,
            stack: args.stack,
            stack_size: args.stack_size,
            tls: args.tls,
            set_tid: args.set_tid,
            set_tid_size: args.set_tid_size,
            cgroup: 0,
        }
    }
}

const CLONE_VM: usize = 0x00000100; // 共享地址空间
const CLONE_FS: usize = 0x00000200; // 共享 fs_struct（根目录/工作目录）
const CLONE_FILES: usize = 0x00000400; // 共享文件描述符表
const CLONE_SIGHAND: usize = 0x00000800; // 共享信号处理函数表
const CLONE_VFORK: usize = 0x00004000; // 子进程 exec/exit 前挂起父进程
const CLONE_SETTLS: usize = 0x00080000; // 设置子任务 TLS 指针
const CLONE_PARENT_SETTID: usize = 0x00100000; // 向父地址空间写入子 TID
const CLONE_CHILD_CLEARTID: usize = 0x00200000; // 子任务退出时清零 ctid 并 futex 唤醒
const CLONE_CHILD_SETTID: usize = 0x01000000; // 向子地址空间写入 TID
const CLONE_THREAD: usize = 0x00010000; // 创建线程（共享 tgid）
const CLONE_SYSVSEM: usize = 0x00040000; // 共享 System V 信号量（todo）
const CLONE_PIDFD: usize = 0x00001000;
const CLONE_NEWNS: usize = 0x00020000; // 创建新的 mount namespace
const CLONE_DETACHED: usize = 0x00400000; // 历史标志：父进程不关心子进程退出信号（已废弃但仍可能出现）
const CLONE_CLEAR_SIGHAND: usize = 0x1_0000_0000; // 重置子进程的信号处理函数表（即子进程单独开设 sighand）

///wait系的参数
const P_ALL: i32 = 0;
const P_PID: i32 = 1;
const P_PGID: i32 = 2;

const WNOHANG: i32 = 0x0000_0001;
const WSTOPPED: i32 = 0x0000_0002;
const WEXITED: i32 = 0x0000_0004;
const WCONTINUED: i32 = 0x0000_0008;
const WNOWAIT: i32 = 0x0100_0000;

const CLD_EXITED: i32 = 1;
const CLD_KILLED: i32 = 2;
const CLD_DUMPED: i32 = 3;
const SIGCHLD_NUM: i32 = 17;

fn default_signal_terminates(signal: SignalFlags) -> bool {
    !matches!(
        signal,
        SignalFlags::SIGCHLD
            | SignalFlags::SIGURG
            | SignalFlags::SIGWINCH
            | SignalFlags::SIGSTOP
            | SignalFlags::SIGCONT
    )
}

fn should_force_default_signal_exit(proc: &Arc<TaskControlBlock>, signal: SignalFlags) -> bool {
    if signal.contains(SignalFlags::SIGKILL) {
        return true;
    }
    let Some(signum) = signal.number() else {
        return false;
    };
    let proc_inner = proc.inner_exclusive_access();
    proc_inner
        .signal_hand
        .exclusive_access()
        .action(signum - 1)
        .handler
        == 0
        && default_signal_terminates(signal)
}

pub const UTIME_NOW: usize = 0x3fffffff;
pub const UTIME_OMIT: usize = 0x3ffffffe;

fn timespec_to_ns(ts: &TimeSpec) -> Option<usize> {
    ts.tv_sec
        .checked_mul(1_000_000_000)
        .and_then(|sec_ns| sec_ns.checked_add(ts.tv_nsec))
}

fn ns_to_timespec(ns: usize) -> TimeSpec {
    TimeSpec {
        tv_sec: ns / 1_000_000_000,
        tv_nsec: ns % 1_000_000_000,
    }
}

fn clock_now_ns(clock_id: usize) -> usize {
    match clock_id {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE => current_wallclock_ns() as usize,
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_COARSE | _ => monotonic_now_ns(),
    }
}

fn monotonic_now_ns() -> usize {
    get_time_us().saturating_mul(1_000)
}

/// nanosleep 核心实现：忙等 + 信号中断检测
fn nanosleep_impl(req: &TimeSpec, rem: *mut TimeSpec) -> isize {
    let start_ns = clock_now_ns(CLOCK_MONOTONIC);
    let mm = current_user_mm();

    let duration_ns = if let Some(ns) = timespec_to_ns(req) {
        ns
    } else {
        return EINVAL.as_isize();
    };
    let deadline_ns = start_ns.saturating_add(duration_ns);

    info!(
        "[SLEEP-IN] PID {} start_ns: {}, duration_ns: {}",
        current_task().unwrap().getpid(),
        start_ns,
        duration_ns
    );
    while clock_now_ns(CLOCK_MONOTONIC) < deadline_ns {
        //   1. 检查是否有未屏蔽的信号到来
        let task = current_task().unwrap();
        let (thread_pending, blocked, signal) = {
            let inner = task.inner_exclusive_access();
            (inner.pending.flags(), inner.blocked, inner.signal.clone())
        };
        let pending =
            (thread_pending | signal.exclusive_access().pending_flags()).bits() & !blocked.bits();
        drop(task);

        if pending != 0 {
            //   2. 如果有信号，必须提早醒来 (Interrupted system call)
            // 计算还剩下多少时间没睡完
            let now_ns = clock_now_ns(CLOCK_MONOTONIC);
            let rem_ns = deadline_ns.saturating_sub(now_ns);

            // 如果用户传入了 rem 指针，把剩下的时间写进去
            if rem as usize != 0 {
                if write_user(&mm, rem, ns_to_timespec(rem_ns)).is_err() {
                    return EFAULT.as_isize();
                }
            }

            //   3. 返回 -EINTR (-4)，触发外层的 trap_handler 调用 handle_signals
            return EINTR.as_isize();
        }

        // 没有信号，阻塞到睡眠队列，等待调度器按时间戳唤醒
        crate::process::sleep_current_until(deadline_ns);
    }

    // 正常睡醒，返回 0
    0
}

struct TemporarySignalMaskGuard {
    task: Arc<TaskControlBlock>,
    original_mask: SignalFlags,
    effective_mask: SignalFlags,
}

impl Drop for TemporarySignalMaskGuard {
    fn drop(&mut self) {
        self.task.inner_exclusive_access().blocked = self.original_mask;
    }
}

fn install_temporary_signal_mask(
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> Result<Option<TemporarySignalMaskGuard>, isize> {
    if sigmask_ptr == 0 {
        return Ok(None);
    }
    if sigsetsize != core::mem::size_of::<usize>() {
        return Err(EINVAL.as_isize());
    }

    let mm = current_user_mm();
    let Ok(mask_bits) = read_user(&mm, sigmask_ptr as *const usize) else {
        return Err(EFAULT.as_isize());
    };
    let mut temporary_mask = SignalFlags::from_bits_truncate(mask_bits as u64);
    temporary_mask.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    let task = current_task().unwrap();
    let original_mask = {
        let mut inner = task.inner_exclusive_access();
        let original = inner.blocked;
        inner.blocked = temporary_mask;
        original
    };
    Ok(Some(TemporarySignalMaskGuard {
        task,
        original_mask,
        effective_mask: temporary_mask,
    }))
}

fn has_interrupting_signal(effective_mask: Option<SignalFlags>) -> bool {
    let task = current_task().unwrap();
    let inner = task.inner_exclusive_access();
    let pending = inner.pending.flags() | inner.signal.exclusive_access().pending_flags();
    let blocked = effective_mask.unwrap_or(inner.blocked);
    let mut deliverable = pending;
    deliverable.remove(blocked);
    deliverable.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    // SIGKILL/SIGSTOP always interrupt.  Signals ignored explicitly, and
    // signals whose default action is ignore, must not turn a poll-family wait into
    // EINTR (SIGCHLD is the important case for this test: the child exits
    // immediately after writing the watched socket).
    if pending.intersects(SignalFlags::SIGKILL | SignalFlags::SIGSTOP) {
        return true;
    }
    let actions = inner.signal_hand.exclusive_access();
    let mut bits = deliverable.bits();
    while bits != 0 {
        let sig = bits.trailing_zeros() as usize;
        bits &= !(1u64 << sig);
        let action = actions.action(sig);
        if action.handler == 1 {
            continue;
        }
        if action.handler == 0 {
            let flag = SignalFlags::from_bits(1u64 << sig).unwrap();
            if matches!(
                flag,
                SignalFlags::SIGCHLD | SignalFlags::SIGURG | SignalFlags::SIGWINCH
            ) {
                continue;
            }
        }
        return true;
    }
    false
}

fn append_poll_wait_queue(
    queues: &mut Vec<Arc<MPSafeCell<WaitQueue>>>,
    queue: Arc<MPSafeCell<WaitQueue>>,
) {
    if !queues.iter().any(|existing| Arc::ptr_eq(existing, &queue)) {
        queues.push(queue);
    }
}

fn pollfd_user_ptr(ufds_ptr: usize, index: usize) -> Option<*mut PollFd> {
    let offset = index.checked_mul(core::mem::size_of::<PollFd>())?;
    ufds_ptr.checked_add(offset).map(|ptr| ptr as *mut PollFd)
}

/// Scan the caller's pollfd array and write every revents field.  Keeping the
/// Arc clones from the fd table until queue discovery pins the same open-file
/// descriptions even if another thread closes and reuses one of the fd slots.
fn ppoll_collect_ready(
    mm: &MemorySet,
    ufds_ptr: usize,
    nfds: usize,
) -> Result<(usize, Vec<Arc<MPSafeCell<WaitQueue>>>), isize> {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let fd_table = files.exclusive_access().fds.clone();

    let mut ready_count = 0;
    let mut wait_sources: Vec<(Arc<dyn File + Send + Sync>, u32)> = Vec::new();

    for index in 0..nfds {
        let Some(pollfd_ptr) = pollfd_user_ptr(ufds_ptr, index) else {
            return Err(EFAULT.as_isize());
        };
        let Ok(mut pollfd) = read_user(mm, pollfd_ptr) else {
            return Err(EFAULT.as_isize());
        };
        pollfd.revents = 0;

        if pollfd.fd >= 0 {
            let file = fd_table
                .get(pollfd.fd as usize)
                .and_then(|entry| entry.file.as_ref());
            let Some(file) = file else {
                pollfd.revents = POLLNVAL;
                ready_count += 1;
                if write_user(mm, pollfd_ptr, pollfd).is_err() {
                    return Err(EFAULT.as_isize());
                }
                continue;
            };

            if file.poll_error() {
                pollfd.revents |= POLLERR;
            }
            if file.poll_hangup() {
                pollfd.revents |= POLLHUP;
            }
            let read_ready = pollfd.events & POLLIN != 0 && file.ready_to_read();
            if read_ready {
                pollfd.revents |= POLLIN;
            }
            if pollfd.events & POLLOUT != 0 && file.ready_to_write() {
                pollfd.revents |= POLLOUT;
            }

            if pollfd.revents != 0 {
                ready_count += 1;
            } else {
                wait_sources.push((file.clone(), pollfd.events as u32));
            }
        }

        if write_user(mm, pollfd_ptr, pollfd).is_err() {
            return Err(EFAULT.as_isize());
        }
    }

    if ready_count != 0 {
        return Ok((ready_count, Vec::new()));
    }

    let mut wait_queues = Vec::new();
    for (file, interests) in wait_sources {
        for queue in file.poll_wait_queues(interests) {
            append_poll_wait_queue(&mut wait_queues, queue);
        }
    }
    Ok((0, wait_queues))
}

fn epoll_collect_ready(
    epfd: usize,
) -> Result<(Vec<EpollEvent>, Vec<Arc<MPSafeCell<WaitQueue>>>), isize> {
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let inner = files.exclusive_access();

    let epoll_file_dyn = inner
        .fds
        .get(epfd)
        .and_then(|entry| entry.file.clone())
        .ok_or_else(|| EBADF.as_isize())?;
    let epoll_file = epoll_file_dyn
        .as_any()
        .downcast_ref::<EpollFile>()
        .ok_or_else(|| EINVAL.as_isize())?;

    let mut ready_events = Vec::new();
    let mut wait_queues = Vec::new();

    let list = epoll_file.interest_list.lock();
    let watched_files = epoll_file.watched_files.lock();
    let mut last_ready = epoll_file.last_ready.lock();
    let mut oneshot_disabled = epoll_file.oneshot_disabled.lock();
    for (&fd, &event) in list.iter() {
        let requested_events = event.events;
        if requested_events == 0 {
            last_ready.remove(&fd);
            continue;
        }
        let Some(file) = watched_files.get(&fd) else {
            last_ready.remove(&fd);
            continue;
        };
        if file.as_any().is::<EpollFile>() {
            last_ready.remove(&fd);
            continue;
        }

        let mut revents = 0;
        if file.poll_error() {
            revents |= EPOLLERR;
        }
        if file.poll_hangup() {
            revents |= EPOLLHUP;
        }
        if requested_events & EPOLLIN != 0 && file.ready_to_read() {
            revents |= EPOLLIN;
        }
        if requested_events & EPOLLOUT != 0 && file.ready_to_write() {
            revents |= EPOLLOUT;
        }
        let is_ready = revents != 0;
        let was_ready = last_ready.contains(&fd);
        let edge_triggered = requested_events & EPOLLET != 0;
        let oneshot = requested_events & EPOLLONESHOT != 0;
        let deliver = is_ready
            && !(oneshot && oneshot_disabled.contains(&fd))
            && (!edge_triggered || !was_ready);
        if is_ready {
            last_ready.insert(fd);
        } else {
            last_ready.remove(&fd);
        }
        if deliver {
            let mut ready_event = event;
            ready_event.events = revents;
            ready_events.push(ready_event);
            if oneshot {
                oneshot_disabled.insert(fd);
            }
        }
    }

    // Queue discovery is needed only on the sleeping path.  Avoid taking
    // every source's queue lock when an event is already ready.
    if ready_events.is_empty() {
        append_poll_wait_queue(&mut wait_queues, epoll_file.waiters.clone());
        for (&fd, &event) in list.iter() {
            if event.events == 0 {
                continue;
            }
            let Some(file) = watched_files.get(&fd) else {
                continue;
            };
            if file.as_any().is::<EpollFile>() {
                continue;
            }
            for queue in file.poll_wait_queues(event.events) {
                append_poll_wait_queue(&mut wait_queues, queue);
            }
        }
    }

    Ok((ready_events, wait_queues))
}

fn unregister_poll_waiter(queues: &[Arc<MPSafeCell<WaitQueue>>], tid: usize) {
    for queue in queues {
        queue.exclusive_access().remove_by_tid(tid);
    }
}

/// ppoll mirrors epoll's register-then-recheck protocol, but rechecks the
/// original pollfd array so each wake observes level-triggered readiness.
fn block_on_ppoll_queues(
    mm: &MemorySet,
    ufds_ptr: usize,
    nfds: usize,
    queues: &[Arc<MPSafeCell<WaitQueue>>],
    deadline_ns: Option<usize>,
    effective_mask: Option<SignalFlags>,
) -> Result<Option<usize>, isize> {
    let task = current_task().unwrap();
    let tid = task.gettid();
    let task_cx_ptr = {
        let mut inner = task.inner_exclusive_access();
        let ptr = &mut inner.thread.task_ctx as *mut TaskContext;
        inner.wake_pending = false;
        inner.wake_source_cpu = None;
        inner.state = crate::task::TaskStatus::BlockSaving;
        ptr
    };

    if let Some(deadline_ns) = deadline_ns {
        crate::process::scheduler::nanosleep::register_sleep_task(deadline_ns, task.clone());
    }
    for queue in queues {
        queue.exclusive_access().push_back(task.clone());
    }

    match ppoll_collect_ready(mm, ufds_ptr, nfds) {
        Ok((ready_count, _)) if ready_count > 0 => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            Ok(Some(ready_count))
        }
        Ok(_) if has_interrupting_signal(effective_mask) => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            Ok(None)
        }
        Err(errno) => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            Err(errno)
        }
        Ok(_) => {
            drop(task);
            crate::process::schedule(task_cx_ptr);
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            Ok(None)
        }
    }
}

/// Register first, then check readiness one final time before switching away.
/// A source wake during the registration window sets wake_pending; a state
/// change just before registration is caught by the final scan.
fn block_on_epoll_queues(
    epfd: usize,
    queues: &[Arc<MPSafeCell<WaitQueue>>],
    deadline_ns: Option<usize>,
    effective_mask: Option<SignalFlags>,
) -> Result<Option<Vec<EpollEvent>>, isize> {
    let task = current_task().unwrap();
    let tid = task.gettid();
    let task_cx_ptr = {
        let mut inner = task.inner_exclusive_access();
        let ptr = &mut inner.thread.task_ctx as *mut TaskContext;
        inner.wake_pending = false;
        inner.wake_source_cpu = None;
        inner.state = crate::task::TaskStatus::BlockSaving;
        ptr
    };

    if let Some(deadline_ns) = deadline_ns {
        crate::process::scheduler::nanosleep::register_sleep_task(deadline_ns, task.clone());
    }
    for queue in queues {
        queue.exclusive_access().push_back(task.clone());
    }

    let recheck = epoll_collect_ready(epfd);
    match recheck {
        Ok((ready_events, _)) if !ready_events.is_empty() => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            Ok(Some(ready_events))
        }
        Ok(_) if has_interrupting_signal(effective_mask) => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            // The outer loop observes the pending signal and returns EINTR.
            Ok(None)
        }
        Err(errno) => {
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            let mut inner = task.inner_exclusive_access();
            inner.state = crate::task::TaskStatus::Running;
            inner.wake_pending = false;
            inner.wake_source_cpu = None;
            Err(errno)
        }
        Ok(_) => {
            drop(task);
            crate::process::schedule(task_cx_ptr);
            if deadline_ns.is_some() {
                crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
            }
            unregister_poll_waiter(queues, tid);
            Ok(None)
        }
    }
}

fn write_epoll_events(
    mm: &MemorySet,
    events_ptr: usize,
    maxevents: usize,
    ready_events: &[EpollEvent],
) -> isize {
    for (count, event) in ready_events.iter().take(maxevents).enumerate() {
        let Some(offset) = count.checked_mul(core::mem::size_of::<EpollEvent>()) else {
            return EFAULT.as_isize();
        };
        let Some(event_ptr) = events_ptr.checked_add(offset) else {
            return EFAULT.as_isize();
        };
        if write_user(mm, event_ptr as *mut EpollEvent, *event).is_err() {
            return EFAULT.as_isize();
        }
    }
    core::cmp::min(ready_events.len(), maxevents) as isize
}

fn epoll_pwait_common(
    epfd: usize,
    events_ptr: usize,
    maxevents: i32,
    deadline_ns: Option<usize>,
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> isize {
    if maxevents <= 0 {
        return EINVAL.as_isize();
    }
    if events_ptr == 0 {
        return EFAULT.as_isize();
    }
    const EPOLL_MAX_EVENTS: i32 = 1024;
    let maxevents = maxevents.min(EPOLL_MAX_EVENTS) as usize;

    let mask_guard = match install_temporary_signal_mask(sigmask_ptr, sigsetsize) {
        Ok(guard) => guard,
        Err(errno) => return errno,
    };
    let effective_mask = mask_guard.as_ref().map(|guard| guard.effective_mask);
    let mm = current_user_mm();

    loop {
        if has_interrupting_signal(effective_mask) {
            return EINTR.as_isize();
        }

        let (ready_events, wait_queues) = match epoll_collect_ready(epfd) {
            Ok(result) => result,
            Err(errno) => return errno,
        };
        if !ready_events.is_empty() {
            return write_epoll_events(&mm, events_ptr, maxevents, &ready_events);
        }
        if let Some(deadline_ns) = deadline_ns {
            if get_time_us().saturating_mul(1_000) >= deadline_ns {
                return 0;
            }
        }

        match block_on_epoll_queues(epfd, &wait_queues, deadline_ns, effective_mask) {
            Ok(Some(ready_events)) => {
                return write_epoll_events(&mm, events_ptr, maxevents, &ready_events)
            }
            Ok(None) => {}
            Err(errno) => return errno,
        }
    }
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy)]
struct EpollPwait2TimeSpec {
    tv_sec: i64,
    tv_nsec: i64,
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct SchedParam {
    pub sched_priority: i32,
}

fn resolve_sched_task(pid: isize) -> Result<Arc<TaskControlBlock>, isize> {
    if pid < 0 {
        return Err(EINVAL.as_isize());
    }
    let task = crate::task::current_task().unwrap();
    if pid == 0 || pid as usize == task.gettid() {
        return Ok(task);
    }
    if let Some(task) = tid2task(pid as usize) {
        return Ok(task);
    }
    if let Some(process) = get_process(pid as usize) {
        return Ok(process);
    }
    Err(ESRCH.as_isize())
}

const SIG_BLOCK: usize = 0;
const SIG_UNBLOCK: usize = 1;
const SIG_SETMASK: usize = 2;
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Clone, Copy, Default)]
pub struct Rusage {
    pub ru_utime: TimeVal,  // 用户态运行时间
    pub ru_stime: TimeVal,  // 内核态运行时间
    pub ru_maxrss: isize,   // 最大驻留集大小 (最大使用内存)
    pub ru_ixrss: isize,    // 共享内存大小
    pub ru_idrss: isize,    // 非共享数据大小
    pub ru_isrss: isize,    // 非共享栈大小
    pub ru_minflt: isize,   // 软缺页异常次数
    pub ru_majflt: isize,   // 硬缺页异常次数
    pub ru_nswap: isize,    // 交换出内存的次数
    pub ru_inblock: isize,  // 块输入操作次数
    pub ru_oublock: isize,  // 块输出操作次数
    pub ru_msgsnd: isize,   // 发送 IPC 消息次数
    pub ru_msgrcv: isize,   // 接收 IPC 消息次数
    pub ru_nsignals: isize, // 收到的信号次数
    pub ru_nvcsw: isize,    // 主动上下文切换次数
    pub ru_nivcsw: isize,   // 被动上下文切换次数
}

#[allow(dead_code)]
fn check_sigaction_error(signal: SignalFlags) -> bool {
    if signal == SignalFlags::SIGKILL || signal == SignalFlags::SIGSTOP {
        true
    } else {
        false
    }
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Debug, Clone, Copy)]
pub struct SigInfo {
    pub si_signo: i32, // 信号编号
    pub si_errno: i32, // 错误码
    pub si_code: i32,  // 信号发送原因
    pub _pad0: i32,
    pub si_pid: i32,
    pub si_uid: u32,
    pub si_status: i32,
    pub _pad1: i32,
    // 余下部分保留给 C ABI 中的 union 字段，整结构保持 128 字节。
    pub _pad: [u64; 12],
}
pub type SigSet = usize;

use crate::process::Rlimit64;

const FUTEX_WAIT: i32 = 0;
const FUTEX_WAKE: i32 = 1;
const FUTEX_REQUEUE: i32 = 3;
const FUTEX_CMP_REQUEUE: i32 = 4;
const FUTEX_WAKE_OP: i32 = 5;
const FUTEX_WAIT_BITSET: i32 = 9;
const FUTEX_WAKE_BITSET: i32 = 10;
const FUTEX_PRIVATE_FLAG: i32 = 128;
const FUTEX_CLOCK_REALTIME: i32 = 256;
const FUTEX_CMD_MASK: i32 = !(FUTEX_PRIVATE_FLAG | FUTEX_CLOCK_REALTIME);

/// RISC-V硬件探测系统调用的用户态ABI。
#[cfg(target_arch = "riscv64")]
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct RiscvHwprobe {
    pub key: i64,
    pub value: u64,
}

#[cfg(target_arch = "riscv64")]
fn fill_hwprobe_value(pair: &mut RiscvHwprobe) {
    pair.value = match pair.key {
        // 0~2分别是厂商、架构和实现ID，当前内核未缓存这些CSR。
        0..=2 => 0,
        // key 3：支持Linux定义的IMA基础行为。
        3 => 1,
        // key 4：当前目标明确支持F、D和C；对应bit 0和bit 1。
        4 => (1 << 0) | (1 << 1),
        // key 7：用户态可使用的最高虚拟地址。
        7 => (crate::USER_APP_MAX_SIZE - 1) as u64,
        // key 8：time CSR频率。
        8 => crate::arch::config::CLOCK_FREQ as u64,
        // 已知但暂时无法准确探测的性能、缓存块和厂商扩展保守返回0。
        5..=6 | 9..=16 => 0,
        _ => {
            pair.key = -1;
            0
        }
    };
}
