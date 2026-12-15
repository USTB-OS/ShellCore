pub mod processor;
pub mod runqueue;
pub mod wait;

pub mod nanosleep;
pub(crate) mod rbtree;

mod cfs_rq;
mod deadline_rq;
mod idle_rq;
mod rt_rq;

pub use processor::*;
pub use runqueue::*;
pub use wait::*;

pub use nanosleep::*;

use cfs_rq::*;
use deadline_rq::*;
use idle_rq::*;
use rt_rq::*;

/// 参与调度的 CPU 数量，与当前架构配置保持一致。
pub const CPU_NUM: usize = crate::arch::config::CPU_CORE_NUM;
