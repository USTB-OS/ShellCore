use super::*;

pub fn sys_clock_adjtime(which_clock: i32, tp: *mut Timex) -> isize {
    if tp.is_null() {
        return EFAULT.as_isize();
    }
    if which_clock != CLOCK_REALTIME as i32 {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    let Some(mut tx) = try_translated_read(&mm, tp as *const Timex) else {
        return EFAULT.as_isize();
    };

    if clock_adj_has_invalid_mode_bits(tx.modes) {
        return EINVAL.as_isize();
    }

    if tx.status & !CLOCK_ADJ_VALID_STATUS != 0 {
        return EINVAL.as_isize();
    }

    let requires_privilege = tx.modes != 0 && tx.modes != ADJ_OFFSET_SS_READ;
    if requires_privilege {
        let task = current_task().unwrap();
        let cred = task.inner_exclusive_access().cred.clone();
        if cred.exclusive_access().euid() != 0 {
            return EPERM.as_isize();
        }
    }

    let mut state = CLOCK_ADJ_STATE.lock();
    if tx.modes == ADJ_OFFSET_SS_READ {
        tx.offset = state.pending_single_shot;
    } else {
        if tx.modes & ADJ_OFFSET_SINGLESHOT == ADJ_OFFSET_SINGLESHOT {
            state.pending_single_shot = tx.offset;
            state.offset = tx.offset;
        }

        if tx.modes & ADJ_OFFSET != 0 {
            if !(-512_000..=512_000).contains(&tx.offset) {
                return EINVAL.as_isize();
            }
            state.offset = tx.offset;
        }
        if tx.modes & ADJ_FREQUENCY != 0 {
            if !(-32_768_000..=32_768_000).contains(&tx.freq) {
                return EINVAL.as_isize();
            }
            state.freq = tx.freq;
        }
        if tx.modes & ADJ_MAXERROR != 0 {
            state.maxerror = tx.maxerror;
        }
        if tx.modes & ADJ_ESTERROR != 0 {
            state.esterror = tx.esterror;
        }
        if tx.modes & ADJ_STATUS != 0 {
            state.status = clock_adj_write_status(state.status, tx.status);
        }
        if tx.modes & ADJ_TIMECONST != 0 {
            state.constant = tx.constant;
        }
        if tx.modes & ADJ_TAI != 0 {
            state.tai = tx.tai;
        }
        if tx.modes & ADJ_NANO != 0 {
            state.is_nano = true;
            state.status |= STA_NANO;
        }
        if tx.modes & ADJ_MICRO != 0 {
            state.is_nano = false;
            state.status &= !STA_NANO;
        }
        if tx.modes & ADJ_TICK != 0 {
            if !(9_000..=11_000).contains(&tx.tick) {
                return EINVAL.as_isize();
            }
            state.tick = tx.tick;
        }
        if tx.modes & ADJ_SETOFFSET != 0 {
            state.offset = tx.time.tv_sec.saturating_mul(1_000_000) + tx.time.tv_usec;
        }
    }

    let now_ns = current_wallclock_ns();
    tx.offset = state.offset;
    tx.freq = state.freq;
    tx.maxerror = state.maxerror;
    tx.esterror = state.esterror;
    tx.status = state.status;
    tx.constant = state.constant;
    tx.precision = if state.is_nano { 1 } else { 1_000 };
    tx.tolerance = 32768000;
    tx.time.tv_sec = now_ns / 1_000_000_000;
    tx.time.tv_usec = if state.is_nano {
        now_ns % 1_000_000_000
    } else {
        (now_ns % 1_000_000_000) / 1_000
    };
    tx.tick = state.tick;
    tx.ppsfreq = 0;
    tx.jitter = 0;
    tx.shift = 0;
    tx.stabil = 0;
    tx.jitcnt = 0;
    tx.calcnt = 0;
    tx.errcnt = 0;
    tx.stbcnt = 0;
    tx.tai = state.tai;

    if !try_translated_write(&mm, tp, tx) {
        return EFAULT.as_isize();
    }

    clock_adj_result_from_status(state.status)
}
