//! 内存管理系统调用。

mod brk;
mod get_mempolicy;
mod madvise;
mod membarrier;
mod mincore;
mod mlock;
mod mmap;
mod mprotect;
mod mremap;
mod msync;
mod munmap;

pub use brk::sys_brk;
pub use get_mempolicy::sys_get_mempolicy;
pub use madvise::sys_madvise;
pub use membarrier::sys_membarrier;
pub use mincore::sys_mincore;
pub use mlock::sys_mlock;
pub use mmap::sys_mmap;
pub use mprotect::sys_mprotect;
pub use mremap::sys_mremap;
pub use msync::sys_msync;
pub use munmap::sys_munmap;

use super::Errno::*;
use super::*;
use crate::{mm::mmap::MMapFlags, PAGE_SIZE, USER_APP_MAX_SIZE};

const MREMAP_MAYMOVE: usize = 1;
const MREMAP_FIXED: usize = 2;
