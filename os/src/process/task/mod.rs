mod access;
mod clone;
pub(crate) mod clone_flags;
pub mod context;
pub mod cred;
pub mod exec;
pub mod exit;
pub mod files;
pub mod fs;
pub mod limits;
pub mod sched;
pub mod status;
pub mod tcb;
pub mod vfork;
pub mod worker;

pub use context::*;
pub use cred::*;
pub use files::*;
pub use fs::*;
pub use limits::*;
pub use sched::*;
pub use status::*;
pub use tcb::*;
pub use vfork::VforkCompletion;

// Explicit compatibility surface for legacy `crate::task::*` callers.
pub use crate::process::{
    add_initproc, add_task, block_current_and_run_next, current_add_signal, current_task,
    current_tid, current_trap_cx, current_user_mm, current_user_token, exit_current_and_run_next,
    get_process, handle_signals, kstack_alloc, run_tasks, suspend_current_and_run_next,
    wake_up_one, KernelStack, SignalAction, SignalActions, SignalFlags, MAX_SIG,
};
