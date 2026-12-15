//! Global task registry indexed by thread ID.

use crate::process::scheduler::enqueue_new_task;
use crate::process::TaskStruct;
use crate::sync::MPSafeCell;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use lazy_static::*;

lazy_static! {
    pub(super) static ref TID2TCB: MPSafeCell<BTreeMap<usize, Arc<TaskStruct>>> =
        MPSafeCell::new(BTreeMap::new());
}

pub(crate) fn tasks() -> alloc::vec::Vec<Arc<TaskStruct>> {
    TID2TCB.exclusive_access().values().cloned().collect()
}

pub(crate) fn threads(pid: usize) -> alloc::vec::Vec<Arc<TaskStruct>> {
    TID2TCB
        .exclusive_access()
        .values()
        .filter(|t| t.getpid() == pid)
        .cloned()
        .collect()
}

/// Only the last departing thread can publish the group's exit.
pub(super) fn unregister(task: &TaskStruct) -> bool {
    let mut tasks = TID2TCB.exclusive_access();
    tasks.remove(&task.gettid());
    !tasks.values().any(|t| t.getpid() == task.getpid())
}

pub fn get_process(pid: usize) -> Option<Arc<TaskStruct>> {
    let tasks = TID2TCB.exclusive_access();
    tasks
        .get(&pid)
        .filter(|task| task.getpid() == pid)
        .cloned()
        .or_else(|| tasks.values().find(|task| task.getpid() == pid).cloned())
}

pub fn list_pids() -> alloc::vec::Vec<usize> {
    let tasks = TID2TCB.exclusive_access();
    let mut pids = tasks
        .values()
        .map(|task| task.getpid())
        .collect::<alloc::vec::Vec<_>>();
    pids.sort_unstable();
    pids.dedup();
    pids
}

pub fn add_task(task: Arc<TaskStruct>) {
    debug!("[kernel] TaskManager::add_task: pid={}", task.getpid());
    TID2TCB
        .exclusive_access()
        .insert(task.gettid(), Arc::clone(&task));
    let fallback_cpu = task.inner_exclusive_access().sched.cpu;
    enqueue_new_task(task, fallback_cpu);
}

pub fn tid2task(tid: usize) -> Option<Arc<TaskStruct>> {
    let map = TID2TCB.exclusive_access();
    map.get(&tid).map(Arc::clone)
}
