use super::*;
use crate::fs::epoll::{EpollEvent, EpollFile, EventFile};
use crate::mm::MemorySet;
use alloc::collections::{BTreeMap, VecDeque};

mod epoll_create1;
mod epoll_ctl;
mod epoll_pwait;
mod epoll_pwait2;
mod epoll_wait;
mod eventfd2;
mod mask;
mod ppoll;
mod pselect6;
use mask::*;

pub use epoll_create1::sys_epoll_create1;
pub use epoll_ctl::sys_epoll_ctl;
pub use epoll_pwait::sys_epoll_pwait;
pub use epoll_pwait2::sys_epoll_pwait2;
pub use epoll_wait::sys_epoll_wait;
pub use eventfd2::sys_eventfd2;
pub use ppoll::sys_ppoll;
pub use pselect6::sys_pselect6;

const EPOLLONESHOT: u32 = 1 << 30;
const EPOLLET: u32 = 1 << 31;

#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes)]
#[repr(C)]
pub struct PollFd {
    pub fd: i32,      // 监视的文件描述符
    pub events: i16,  // 事件
    pub revents: i16, // 内核返回的实际发生的事件
}

const POLLNVAL: i16 = 0x020;

fn append_poll_wait_queue(queues: &mut Vec<PollQueue>, queue: PollQueue) {
    if !queues.iter().any(|existing| Arc::ptr_eq(existing, &queue)) {
        queues.push(queue);
    }
}

fn pollfd_user_ptr(ufds_ptr: usize, index: usize) -> Option<*mut PollFd> {
    let offset = index.checked_mul(core::mem::size_of::<PollFd>())?;
    ufds_ptr.checked_add(offset).map(|ptr| ptr as *mut PollFd)
}

/// Scan the caller's pollfd array and write every revents field.  Keeping the
/// Arc clones from the fd table until queue discovery pins the same open-file
/// descriptions even if another thread closes and reuses one of the fd slots.
fn ppoll_collect_ready(
    mm: &MemorySet,
    ufds_ptr: usize,
    nfds: usize,
) -> Result<(usize, Vec<PollQueue>), isize> {
    let task = current_task().unwrap();
    let files = task.files();
    let fd_table = files.exclusive_access().fds.clone();

    let mut ready_count = 0;
    let mut wait_sources: Vec<(Arc<dyn File>, PollEvents)> = Vec::new();

    for index in 0..nfds {
        let Some(pollfd_ptr) = pollfd_user_ptr(ufds_ptr, index) else {
            return Err(EFAULT.as_isize());
        };
        let Ok(mut pollfd) = read_user(mm, pollfd_ptr) else {
            return Err(EFAULT.as_isize());
        };
        pollfd.revents = 0;

        if pollfd.fd >= 0 {
            let file = fd_table
                .get(pollfd.fd as usize)
                .and_then(|entry| entry.file.as_ref());
            let Some(file) = file else {
                pollfd.revents = POLLNVAL;
                ready_count += 1;
                if write_user(mm, pollfd_ptr, pollfd).is_err() {
                    return Err(EFAULT.as_isize());
                }
                continue;
            };

            let interests = PollEvents::from_bits_truncate(pollfd.events as u32);
            pollfd.revents = file.poll(interests).bits() as i16;

            if pollfd.revents != 0 {
                ready_count += 1;
            } else {
                wait_sources.push((file.clone(), interests));
            }
        }

        if write_user(mm, pollfd_ptr, pollfd).is_err() {
            return Err(EFAULT.as_isize());
        }
    }

    if ready_count != 0 {
        return Ok((ready_count, Vec::new()));
    }

    let mut wait_queues = Vec::new();
    for (file, interests) in wait_sources {
        for queue in file.poll_wait_queues(interests) {
            append_poll_wait_queue(&mut wait_queues, queue);
        }
    }
    Ok((0, wait_queues))
}

fn epoll_collect_ready(
    epfd: usize,
    maxevents: usize,
) -> Result<(Vec<EpollEvent>, Vec<PollQueue>), isize> {
    let task = current_task().unwrap();
    let files = task.files();
    let inner = files.exclusive_access();

    let epoll_file_dyn = inner
        .fds
        .get(epfd)
        .and_then(|entry| entry.file.clone())
        .ok_or_else(|| EBADF.as_isize())?;
    drop(inner);
    let epoll_file = epoll_file_dyn
        .as_any()
        .downcast_ref::<EpollFile>()
        .ok_or_else(|| EINVAL.as_isize())?;

    let mut ready_events = Vec::new();
    let mut wait_queues = Vec::new();

    let list = epoll_file.interest_list.lock();
    let watched_files = epoll_file.watched_files.lock();
    let mut last_ready = epoll_file.last_ready.lock();
    let mut oneshot_disabled = epoll_file.oneshot_disabled.lock();
    for (&fd, &event) in list.iter() {
        let requested_events = event.events;
        let Some(file) = watched_files.get(&fd) else {
            last_ready.remove(&fd);
            continue;
        };
        if file.as_any().is::<EpollFile>() {
            last_ready.remove(&fd);
            continue;
        }

        let interests = PollEvents::from_bits_truncate(requested_events);
        let revents = file.poll(interests).bits();
        let is_ready = revents != 0;
        let was_ready = last_ready.contains(&fd);
        let edge_triggered = requested_events & EPOLLET != 0;
        let oneshot = requested_events & EPOLLONESHOT != 0;
        let deliver = is_ready
            && !(oneshot && oneshot_disabled.contains(&fd))
            && (!edge_triggered || !was_ready);
        if is_ready {
            last_ready.insert(fd);
        } else {
            last_ready.remove(&fd);
        }
        if deliver {
            let mut ready_event = event;
            ready_event.events = revents;
            ready_events.push(ready_event);
            if oneshot {
                oneshot_disabled.insert(fd);
            }
            // 未放进本次结果的事件必须保留单次通知和边沿状态。
            if ready_events.len() == maxevents {
                break;
            }
        }
    }

    // Queue discovery is needed only on the sleeping path.  Avoid taking
    // every source's queue lock when an event is already ready.
    if ready_events.is_empty() {
        append_poll_wait_queue(&mut wait_queues, epoll_file.waiters.clone());
        for (&fd, &event) in list.iter() {
            let Some(file) = watched_files.get(&fd) else {
                continue;
            };
            if file.as_any().is::<EpollFile>() {
                continue;
            }
            for queue in file.poll_wait_queues(PollEvents::from_bits_truncate(event.events)) {
                append_poll_wait_queue(&mut wait_queues, queue);
            }
        }
    }

    Ok((ready_events, wait_queues))
}

fn unregister_poll_waiter(queues: &[PollQueue], tid: usize) {
    for queue in queues {
        queue.exclusive_access().remove_by_tid(tid);
    }
}

/// 注册后复查。注册期间的唤醒由 BlockSaving 记录，提前返回也要撤销所有等待。
fn block_on_poll_queues<T>(
    queues: &[PollQueue],
    deadline_ns: Option<usize>,
    effective_mask: Option<SignalFlags>,
    recheck: impl FnOnce() -> Result<Option<T>, isize>,
) -> Result<Option<T>, isize> {
    let task = current_task().unwrap();
    let tid = task.gettid();
    let task_cx_ptr = task.prepare_poll();
    if let Some(deadline_ns) = deadline_ns {
        crate::process::scheduler::nanosleep::register_sleep_task(deadline_ns, task.clone());
    }
    for queue in queues {
        queue.exclusive_access().push_back(task.clone());
    }

    let result = recheck();
    if matches!(result, Ok(None)) && !has_interrupting_signal(effective_mask) {
        drop(task);
        crate::process::schedule(task_cx_ptr);
    } else {
        task.cancel_poll();
    }
    if deadline_ns.is_some() {
        crate::process::scheduler::nanosleep::cancel_sleep_task(tid);
    }
    unregister_poll_waiter(queues, tid);
    result
}

fn write_epoll_events(
    mm: &MemorySet,
    events_ptr: usize,
    maxevents: usize,
    ready_events: &[EpollEvent],
) -> isize {
    for (count, event) in ready_events.iter().take(maxevents).enumerate() {
        let Some(offset) = count.checked_mul(core::mem::size_of::<EpollEvent>()) else {
            return EFAULT.as_isize();
        };
        let Some(event_ptr) = events_ptr.checked_add(offset) else {
            return EFAULT.as_isize();
        };
        if write_user(mm, event_ptr as *mut EpollEvent, *event).is_err() {
            return EFAULT.as_isize();
        }
    }
    core::cmp::min(ready_events.len(), maxevents) as isize
}

fn epoll_pwait_common(
    epfd: usize,
    events_ptr: usize,
    maxevents: i32,
    deadline_ns: Option<usize>,
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> isize {
    if maxevents <= 0 {
        return EINVAL.as_isize();
    }
    if events_ptr == 0 {
        return EFAULT.as_isize();
    }
    const EPOLL_MAX_EVENTS: i32 = 1024;
    let maxevents = maxevents.min(EPOLL_MAX_EVENTS) as usize;

    let mask_guard = match install_temporary_signal_mask(sigmask_ptr, sigsetsize) {
        Ok(guard) => guard,
        Err(errno) => return errno,
    };
    let effective_mask = mask_guard.as_ref().map(|guard| guard.effective_mask);
    let mm = current_user_mm();

    loop {
        if has_interrupting_signal(effective_mask) {
            return EINTR.as_isize();
        }

        let (ready_events, wait_queues) = match epoll_collect_ready(epfd, maxevents) {
            Ok(result) => result,
            Err(errno) => return errno,
        };
        if !ready_events.is_empty() {
            return write_epoll_events(&mm, events_ptr, maxevents, &ready_events);
        }
        if let Some(deadline_ns) = deadline_ns {
            if get_time_us().saturating_mul(1_000) >= deadline_ns {
                return 0;
            }
        }

        match block_on_poll_queues(&wait_queues, deadline_ns, effective_mask, || {
            let (events, _) = epoll_collect_ready(epfd, maxevents)?;
            Ok((!events.is_empty()).then_some(events))
        }) {
            Ok(Some(ready_events)) => {
                return write_epoll_events(&mm, events_ptr, maxevents, &ready_events)
            }
            Ok(None) => {}
            Err(errno) => return errno,
        }
    }
}

#[repr(C)]
#[derive(zerocopy::FromBytes, Clone, Copy)]
struct EpollPwait2TimeSpec {
    tv_sec: i64,
    tv_nsec: i64,
}
