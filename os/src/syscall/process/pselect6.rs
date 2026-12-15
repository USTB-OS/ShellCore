use super::*;

pub fn sys_pselect6(
    nfds: usize,
    readfds_ptr: *mut usize,
    writefds_ptr: *mut usize,
    exceptfds_ptr: *mut usize,
    timeout: *const usize,
    sigmask_arg: *const usize,
) -> isize {
    let nfds = nfds.min(64);
    let task = current_task().unwrap();
    let files = task.inner_exclusive_access().files.clone();
    let mm = current_user_mm();

    let signal_mask_guard = if sigmask_arg as usize != 0 {
        let Ok([mask_ptr, sigsetsize]) = read_user(&mm, sigmask_arg.cast::<[usize; 2]>()) else {
            return EFAULT.as_isize();
        };
        match install_temporary_signal_mask(mask_ptr, sigsetsize) {
            Ok(guard) => guard,
            Err(errno) => return errno,
        }
    } else {
        None
    };

    let effective_mask = signal_mask_guard.as_ref().map(|guard| guard.effective_mask);
    let read_set = |ptr: *mut usize| {
        if ptr.is_null() {
            Ok(0)
        } else {
            read_user(&mm, ptr)
        }
    };
    let (Ok(read), Ok(write), Ok(except)) = (
        read_set(readfds_ptr),
        read_set(writefds_ptr),
        read_set(exceptfds_ptr),
    ) else {
        return EFAULT.as_isize();
    };
    let deadline_ns = if timeout.is_null() {
        None
    } else {
        let Ok(ts) = read_user(&mm, timeout.cast::<TimeSpec>()) else {
            return EFAULT.as_isize();
        };
        if ts.tv_nsec >= 1_000_000_000 || (ts.tv_sec as isize) < 0 {
            return EINVAL.as_isize();
        }
        let ns = ts
            .tv_sec
            .saturating_mul(1_000_000_000)
            .saturating_add(ts.tv_nsec);
        Some(get_time_us().saturating_mul(1000).saturating_add(ns))
    };

    let mut sources = Vec::new();
    {
        let table = files.exclusive_access();
        for fd in 0..nfds {
            let bit = 1usize << fd;
            if (read | write | except) & bit == 0 {
                continue;
            }
            let Some(file) = table.fds.get(fd).and_then(|entry| entry.file.clone()) else {
                return EBADF.as_isize();
            };
            let mut interests = PollEvents::empty();
            interests.set(PollEvents::IN, read & bit != 0);
            interests.set(PollEvents::OUT, write & bit != 0);
            sources.push((bit, file, interests));
        }
    }
    let scan = || {
        let mut readable = 0usize;
        let mut writable = 0usize;
        for &(bit, ref file, interests) in &sources {
            let events = file.poll(interests);
            if read & bit != 0
                && events.intersects(PollEvents::IN | PollEvents::HUP | PollEvents::ERR)
            {
                readable |= bit;
            }
            if write & bit != 0 && events.intersects(PollEvents::OUT | PollEvents::ERR) {
                writable |= bit;
            }
        }
        (readable, writable)
    };
    let (readable, writable) = loop {
        if has_interrupting_signal(effective_mask) {
            return EINTR.as_isize();
        }
        crate::net::net_poll();
        let ready = scan();
        if ready != (0, 0)
            || deadline_ns.is_some_and(|end| get_time_us().saturating_mul(1000) >= end)
        {
            break ready;
        }
        let mut queues = Vec::new();
        for (_, file, interests) in &sources {
            for queue in file.poll_wait_queues(*interests) {
                append_poll_wait_queue(&mut queues, queue);
            }
        }
        match block_on_poll_queues(&queues, deadline_ns, effective_mask, || {
            let ready = scan();
            Ok((ready != (0, 0)).then_some(ready))
        }) {
            Ok(Some(ready)) => break ready,
            Ok(None) => {}
            Err(errno) => return errno,
        }
    };
    for (ptr, ready) in [
        (readfds_ptr, readable),
        (writefds_ptr, writable),
        (exceptfds_ptr, 0),
    ] {
        if !ptr.is_null() && write_user(&mm, ptr, ready).is_err() {
            return EFAULT.as_isize();
        }
    }
    (readable.count_ones() + writable.count_ones()) as isize
}
