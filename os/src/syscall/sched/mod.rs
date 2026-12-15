use super::*;

mod sched_getaffinity;
mod sched_getparam;
mod sched_getscheduler;
mod sched_setaffinity;
mod sched_setparam;
mod sched_setscheduler;
mod set_priority;
mod r#yield;

pub use r#yield::sys_yield;
pub use sched_getaffinity::sys_sched_getaffinity;
pub use sched_getparam::sys_sched_getparam;
pub use sched_getscheduler::sys_sched_getscheduler;
pub use sched_setaffinity::sys_sched_setaffinity;
pub use sched_setparam::sys_sched_setparam;
pub use sched_setscheduler::sys_sched_setscheduler;
pub use set_priority::sys_set_priority;

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct SchedParam {
    pub sched_priority: i32,
}

fn resolve_sched_task(pid: isize) -> Result<Arc<TaskStruct>, isize> {
    if pid < 0 {
        return Err(EINVAL.as_isize());
    }
    let task = crate::task::current_task().unwrap();
    if pid == 0 || pid as usize == task.gettid() {
        return Ok(task);
    }
    if let Some(task) = tid2task(pid as usize) {
        return Ok(task);
    }
    if let Some(process) = get_process(pid as usize) {
        return Ok(process);
    }
    Err(ESRCH.as_isize())
}
