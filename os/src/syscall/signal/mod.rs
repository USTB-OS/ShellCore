use super::*;
use crate::process::signal::{SignalAltStack, SS_AUTODISARM, SS_DISABLE};

mod kill;
mod rt_sigaction;
mod rt_sigpending;
mod rt_sigreturn;
mod rt_sigsuspend;
mod rt_sigtimedwait;
mod sigaction;
mod sigaltstack;
mod sigprocmask;
mod sigreturn;
mod tgkill;
mod tkill;

pub use kill::sys_kill;
pub use rt_sigaction::sys_rt_sigaction;
pub use rt_sigpending::sys_rt_sigpending;
pub use rt_sigreturn::sys_rt_sigreturn;
pub use rt_sigsuspend::sys_rt_sigsuspend;
pub use rt_sigtimedwait::sys_rt_sigtimedwait;
pub use sigaction::sys_sigaction;
pub use sigaltstack::sys_sigaltstack;
pub use sigprocmask::sys_sigprocmask;
pub use sigreturn::sys_sigreturn;
pub use tgkill::sys_tgkill;
pub use tkill::sys_tkill;

fn check_sigaction_error(signal: SignalFlags) -> bool {
    signal.intersects(SignalFlags::SIGKILL | SignalFlags::SIGSTOP)
}
