use super::*;
use crate::process::Rlimit64;
use crate::syscall::fs::path::read_path;

mod clone;
mod clone3;
mod clone_args;
mod exec;
mod exit;
mod exit_group;
mod fork;
mod futex;
mod get_robust_list;
mod getpgid;
mod getpid;
mod getppid;
mod getrusage;
mod getsid;
mod gettid;
mod personality;
mod getrlimit;
mod setrlimit;
mod prlimit64;
mod resq;
mod set_robust_list;
mod set_tid_address;
mod setpgid;
mod setsid;
mod spawn;
mod unshare;
mod wait4;
mod waitid;
use crate::process::task::clone_flags::*;
pub use clone_args::CloneArgs;
use clone_args::{CloneArgsV0, CloneArgsV1};

pub use clone::sys_clone;
pub use clone3::sys_clone3;
pub use exec::sys_exec;
pub use exit::sys_exit;
pub use exit_group::sys_exit_group;
pub use fork::sys_fork;
pub use futex::sys_futex;
pub use get_robust_list::sys_get_robust_list;
pub use getpgid::sys_getpgid;
pub use getpid::sys_getpid;
pub use getppid::sys_getppid;
pub use getrusage::sys_getrusage;
pub use getsid::sys_getsid;
pub use gettid::sys_gettid;
pub use personality::sys_personality;
pub use getrlimit::sys_getrlimit;
pub use setrlimit::sys_setrlimit;
pub use prlimit64::sys_prlimit64;
pub use resq::sys_resq;
pub use set_robust_list::sys_set_robust_list;
pub use set_tid_address::sys_set_tid_address;
pub use setpgid::sys_setpgid;
pub use setsid::sys_setsid;
pub use spawn::sys_spawn;
pub use unshare::sys_unshare;
pub use wait4::sys_wait4;
pub use waitid::sys_waitid;

///wait系的参数
const P_ALL: i32 = 0;
const P_PID: i32 = 1;
const P_PGID: i32 = 2;

const WNOHANG: i32 = 0x0000_0001;
const WEXITED: i32 = 0x0000_0004;
const WNOWAIT: i32 = 0x0100_0000;

const CLD_EXITED: i32 = 1;
const CLD_KILLED: i32 = 2;
const CLD_DUMPED: i32 = 3;
const SIGCHLD_NUM: i32 = 17;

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
