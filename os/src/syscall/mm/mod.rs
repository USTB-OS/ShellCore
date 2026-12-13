//! 内存管理相关syscall，暂未完全迁移

mod madvise;
mod mincore;
mod mmap;
mod mremap;
mod msync;
mod munmap;

pub use madvise::sys_madvise;
pub use mincore::sys_mincore;
pub use mmap::sys_mmap;
pub use mremap::sys_mremap;
pub use msync::sys_msync;
pub use munmap::sys_munmap;

use super::Errno::*;
use crate::{PAGE_SIZE, USER_APP_MAX_SIZE, mm::mmap::MMapFlags};
use super::*;

const MREMAP_MAYMOVE: usize = 1;
const MREMAP_FIXED: usize = 2;
