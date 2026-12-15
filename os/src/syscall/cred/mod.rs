use super::*;

mod getegid;
mod geteuid;
mod getgid;
mod getresgid;
mod getresuid;
mod getuid;
mod seteuid;
mod setfsgid;
mod setfsuid;
mod setgid;
mod setreuid;
mod setuid;

pub use getegid::sys_getegid;
pub use geteuid::sys_geteuid;
pub use getgid::sys_getgid;
pub use getresgid::sys_getresgid;
pub use getresuid::sys_getresuid;
pub use getuid::sys_getuid;
pub use seteuid::sys_seteuid;
pub use setfsgid::sys_setfsgid;
pub use setfsuid::sys_setfsuid;
pub use setgid::sys_setgid;
pub use setreuid::sys_setreuid;
pub use setuid::sys_setuid;
