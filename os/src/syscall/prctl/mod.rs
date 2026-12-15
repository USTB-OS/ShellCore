#![allow(unused)]

mod arch_prctl;
mod prctl;

pub use arch_prctl::sys_arch_prctl;
pub use prctl::sys_prctl;

use crate::{mm::read_user_string, process};
use crate::mm::write_user;
use crate::{errno::Errno,process::{current_task,current_user_mm}};
use super::errno::Errno::*;

// 进程名
const PR_SETNAME: usize = 15;
const PR_GETNAME: usize = 16;
// seccomp
const PR_GET_SECCOMP: usize = 21;
const PR_SET_SECCOMP: usize = 22;
// capability
const PR_CAPBSET_READ: usize = 23;
// 时间戳计数器
const PR_GET_TSC: usize = 25;
const PR_SET_TSC: usize = 26;
// 定时器松弛度
const PR_SET_TIMERSLACK: usize = 29;
const PR_GET_TIMERSLACK: usize = 30;
// 子进程收割者
const PR_SET_CHILD_SUBREAPER: usize = 36;
const PR_GET_CHILD_SUBREAPER: usize = 37;
// 禁止提权
const PR_SET_NO_NEW_PRIVS: usize =38;
const PR_GET_NO_NEW_PRIVS: usize = 39;
// 大页禁用标志
const PR_SET_THP_DISABLE: usize = 41;
const PR_GET_THP_DISABLE: usize = 42;
// capability ambient
const PR_CAP_AMBIENT: usize = 47;
// 分支预测控制
const PR_GET_SPECULATION_CTRL: usize = 52;
const PR_SET_SPECULATION_CTRL: usize = 53;

const PR_CAP_AMBIENT_LOWER: usize = 1;
const PR_CAP_AMBIENT_IS_SET: usize = 2;
const PR_CAP_AMBIENT_CLEAR_ALL: usize = 3;

const PR_TSC_ENABLE: usize = 1;
const PR_TSC_SIGSEGV: usize = 2;

const EINVAL: isize = 22;
