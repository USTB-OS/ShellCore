//! File trait & inode(dir, file, pipe, stdin, stdout)

mod file;
mod locks;
mod poll;
mod stat;
pub use file::File;
pub use locks::{file_locks_conflict, lock_ranges_overlap, FileLock};
pub use poll::{PollEvents, PollQueue};
pub use stat::{stat_to_statx, Statfs, Stat, Statx, StatxTimestamp};

mod mapping;
pub(crate) use mapping::FileMapping;
mod vfs;
pub use vfs::{InodeDirectory, InodeMetadata, InodePages, VfsInode};

mod devfs;
mod dir_entry;
mod directory_stream;
mod fifo;
mod file_tree;
mod path;
pub(crate) use path::PATH_MAX_LEN;
mod ino;
mod inode;
mod namespace;
mod pipe;
mod procfs;
mod stdio;
mod userpagefault;

pub mod memfd;
pub use crate::drivers::block::cache::{
    sync_shared_page_cache, PageCache, SHARED_PAGE_CACHE_MANAGER,
};
pub use memfd::*;
mod rootfs;
mod tmpfs;
pub use crate::timer::TimeSpec;
use alloc::string::String;
use alloc::sync::Arc;
pub use fifo::{create_fifo_in_dentry, is_fifo_mode, open_fifo_file, S_IFIFO, S_IFMT};
pub use file_tree::Dentry;
pub use file_tree::ROOT_DENTRY;
pub use ino::get_next_ino;
pub(crate) use namespace::{create_file_in_dentry, rename_child};
pub use procfs::mount_procfs;
pub use rootfs::{set_up_env_final, setup_oscomp_env};
pub use tmpfs::{TmpfsDirInode, TmpfsFileInode};
pub use userpagefault::UserPageFaultInfo;
pub mod epoll;
pub use epoll::{EpollEvent, EpollFile};

pub use inode::{list_apps, make_dir, open_file, OSInode, OpenFlags};
pub use pipe::{make_pipe, Pipe};
pub use stdio::{Stderr, Stdin, Stdout};

pub fn init_test_env() {
    println!("[VFS] Mounting true Tmpfs directories in memory...");
    ROOT_DENTRY.mount_child(String::from("tmp"), Arc::new(TmpfsDirInode::new(0o777)));
    ROOT_DENTRY.mount_child(String::from("var"), Arc::new(TmpfsDirInode::new(0o777)));
}
