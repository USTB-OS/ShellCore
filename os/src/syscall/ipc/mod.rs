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

use crate::{
    auth::{FileMode, PermSet, PermStat},
    ipc::{msg::*, shm::*, namespace::*, IpcPerm},
    mm::{mmap, translated_user_buffer, translated_user_buffer_mut, try_translated_read, try_translated_write},
    process::current_user_mm,
};
use super::*;
use Errno::*;
use bitflags::bitflags;
use alloc::vec;

/// 调用者是否为队列所有者或root
fn ipc_owner_check(perm: &IpcPerm, uid: u32) -> bool {
    uid == 0 || uid == perm.uid || uid == perm.cuid
}

/// 写入权检查
fn ipc_write_check(perm: &IpcPerm, uid: u32, gid: u32) -> bool {
    PermStat::new(FileMode::from_bits_truncate(perm.mode), perm.uid, perm.gid)
        .can_write(uid, gid)
}

/// 读取权检查
fn ipc_read_check(perm: &IpcPerm, uid: u32, gid: u32) -> bool {
    PermStat::new(FileMode::from_bits_truncate(perm.mode), perm.uid, perm.gid)
        .can_read(uid, gid)
}

//
// msg相关
//

/// msgget 标志解析
fn msgget_flags_from(msgflg: usize) -> (MsgGetFlags, u16) {
    let mode = (msgflg & 0o777) as u16;
    let flags = MsgGetFlags::from_bits_truncate(msgflg);
    (flags, mode)
}

//
// shm相关
//

bitflags! {
    struct ShmFlags: i32 {
        const IPC_CREAT = 0o1000;
        const IPC_EXCL = 0o2000;
        const IPC_NOWAIT = 0o4000;

        const SHM_RD = 0o400;
        const SHM_WR = 0o200;

    }
}

const SHM_SIZE_LIMIT: usize = 16 * 1024 * 1024; // 16MB
