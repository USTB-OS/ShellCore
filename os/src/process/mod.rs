//! Task lifecycle, signals, scheduling and process lookup.
use task::TaskStructInner;
pub(crate) mod child_wait;
pub(crate) mod futex;
pub mod id;
pub mod init;
pub mod registry;
pub mod scheduler;
pub mod signal;
pub mod task;
pub mod timer;
pub(crate) mod user_trap;

pub use id::{kstack_alloc, pid_alloc, KernelStack, PidHandle};
pub use scheduler::*;
pub use signal::{
    check_pending_signal, current_add_signal, handle_signals, pending_signal_should_restart,
    take_current_signal_interrupted, SignalAction, SignalActions, SignalFlags, MAX_SIG,
};
pub use task::{
    Cred, FdFlags, FileDescriptor, FileDescriptorTable, FsStruct, Rlimit, Rlimit64, Rlimits,
    TaskContext, TaskStatus, TaskStruct, ThreadStruct,
};
pub use timer::{
    add_posix_timer, check_posix_timers, delete_posix_timer, get_posix_timer_spec,
    remove_posix_timer, remove_process_posix_timers, set_posix_timer, ITimerSpec, KernelSigEvent,
    PosixTimer,
};

pub use init::{add_initproc, INITTASK};
pub use registry::{add_task, get_process, list_pids, tid2task};
pub use task::exit::{exit_current_and_run_next, IDLE_PID};
