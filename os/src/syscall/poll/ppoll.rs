use super::*;

pub fn sys_ppoll(
    ufds_ptr: usize,
    nfds: usize,
    tmo_p: usize,
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> isize {
    debug!(
        "[kernel] sys_ppoll: ufds=0x{:x}, nfds={}, tmo_p=0x{:x}",
        ufds_ptr, nfds, tmo_p
    );
    if ufds_ptr == 0 && nfds > 0 {
        return EFAULT.as_isize();
    }
    // Linux rejects a pollfd array larger than the caller's open-file limit.
    if nfds > current_task().unwrap().nofile_limit() {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let deadline_ns = if tmo_p != 0 {
        let Ok(timespec) = read_user(&mm, tmo_p as *const TimeSpec) else {
            return EFAULT.as_isize();
        };
        if timespec.tv_nsec >= 1_000_000_000 {
            return EINVAL.as_isize();
        }
        let timeout_ns = timespec
            .tv_sec
            .saturating_mul(1_000_000_000)
            .saturating_add(timespec.tv_nsec);
        Some(
            get_time_us()
                .saturating_mul(1_000)
                .saturating_add(timeout_ns),
        )
    } else {
        None
    };

    let mask_guard = match install_temporary_signal_mask(sigmask_ptr, sigsetsize) {
        Ok(guard) => guard,
        Err(errno) => return errno,
    };
    let effective_mask = mask_guard.as_ref().map(|guard| guard.effective_mask);

    loop {
        if has_interrupting_signal(effective_mask) {
            return EINTR.as_isize();
        }

        let (ready_count, wait_queues) = match ppoll_collect_ready(&mm, ufds_ptr, nfds) {
            Ok(result) => result,
            Err(errno) => return errno,
        };
        if ready_count > 0 {
            return ready_count as isize;
        }
        if let Some(deadline_ns) = deadline_ns {
            if get_time_us().saturating_mul(1_000) >= deadline_ns {
                return 0;
            }
        }

        match block_on_poll_queues(&wait_queues, deadline_ns, effective_mask, || {
            let (count, _) = ppoll_collect_ready(&mm, ufds_ptr, nfds)?;
            Ok((count > 0).then_some(count))
        }) {
            Ok(Some(ready_count)) => return ready_count as isize,
            Ok(None) => {}
            Err(errno) => return errno,
        }
    }
}
