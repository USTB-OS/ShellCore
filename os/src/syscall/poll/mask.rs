use super::*;
pub(super) struct TemporarySignalMaskGuard {
    task: Arc<TaskStruct>,
    original_mask: SignalFlags,
    pub(super) effective_mask: SignalFlags,
}

impl Drop for TemporarySignalMaskGuard {
    fn drop(&mut self) {
        self.task.replace_signal_mask(self.original_mask);
    }
}

pub(super) fn install_temporary_signal_mask(
    sigmask_ptr: usize,
    sigsetsize: usize,
) -> Result<Option<TemporarySignalMaskGuard>, isize> {
    if sigmask_ptr == 0 {
        return Ok(None);
    }
    if sigsetsize != core::mem::size_of::<usize>() {
        return Err(EINVAL.as_isize());
    }

    let mm = current_user_mm();
    let Ok(mask_bits) = read_user(&mm, sigmask_ptr as *const usize) else {
        return Err(EFAULT.as_isize());
    };
    let mut temporary_mask = SignalFlags::from_bits_truncate(mask_bits as u64);
    temporary_mask.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    let task = current_task().unwrap();
    let original_mask = task.replace_signal_mask(temporary_mask);
    Ok(Some(TemporarySignalMaskGuard {
        task,
        original_mask,
        effective_mask: temporary_mask,
    }))
}

pub(super) fn has_interrupting_signal(effective_mask: Option<SignalFlags>) -> bool {
    let task = current_task().unwrap();
    let (pending, mask) = task.pending_and_mask();
    let blocked = effective_mask.unwrap_or(mask);
    let mut deliverable = pending;
    deliverable.remove(blocked);
    deliverable.remove(SignalFlags::SIGKILL | SignalFlags::SIGSTOP);

    // SIGKILL/SIGSTOP always interrupt.  Signals ignored explicitly, and
    // signals whose default action is ignore, must not turn a poll-family wait into
    // EINTR (SIGCHLD is the important case for this test: the child exits
    // immediately after writing the watched socket).
    if pending.intersects(SignalFlags::SIGKILL | SignalFlags::SIGSTOP) {
        return true;
    }
    let hand = task.signal_hand();
    let actions = hand.exclusive_access();
    let mut bits = deliverable.bits();
    while bits != 0 {
        let sig = bits.trailing_zeros() as usize;
        bits &= !(1u64 << sig);
        let action = actions.action(sig);
        if action.handler == 1 {
            continue;
        }
        if action.handler == 0 {
            let flag = SignalFlags::from_bits(1u64 << sig).unwrap();
            if matches!(
                flag,
                SignalFlags::SIGCHLD | SignalFlags::SIGURG | SignalFlags::SIGWINCH
            ) {
                continue;
            }
        }
        return true;
    }
    false
}
