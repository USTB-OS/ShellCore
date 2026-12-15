//! IPC相关系统调用实现
//! 目前仅实现了System V消息队列和共享内存
//!

mod msgctl;
mod msgget;
mod msgrcv;
mod msgsnd;
mod shmat;
mod shmctl;
mod shmdt;
mod shmget;

pub use msgctl::sys_msgctl;
pub use msgget::sys_msgget;
pub use msgrcv::sys_msgrcv;
pub use msgsnd::sys_msgsnd;
pub use shmat::sys_shmat;
pub use shmctl::sys_shmctl;
pub use shmdt::sys_shmdt;
pub use shmget::sys_shmget;

use super::*;
use crate::{
    ipc::{msg::*, namespace::*, shm::ShmidDs},
    mm::{mmap, pin_user_readable, pin_user_writable, read_user, write_user},
    process::current_user_mm,
};
use alloc::vec;
use Errno::*;

fn effective_ids() -> (u32, u32) {
    let cred = current_task().unwrap().cred();
    let cred = cred.exclusive_access();
    (cred.euid(), cred.egid())
}
