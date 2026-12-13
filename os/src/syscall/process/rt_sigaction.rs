use super::*;

/// 兼容版
pub fn sys_rt_sigaction(
    signum: i32,
    action: *const SignalAction,
    old_action: *mut SignalAction,
    sigsetsize: usize,
) -> isize {
    if sigsetsize < core::mem::size_of::<u32>() {
        return EINVAL.as_isize();
    } else if signum <= 0 || signum as usize > MAX_SIG {
        return EINVAL.as_isize();
    }

    // 用户态编号从1开始，内核态从0开始，减一
    let table_idx = (signum - 1) as usize;
    let signal = SignalFlags::from_bits_truncate(1u64 << table_idx);

    // 不允许修改kill和stop的处理方式
    if check_sigaction_error(signal) {
        return EINVAL.as_isize();
    }

    let task = current_task().unwrap();
    let signal_hand = task.inner_exclusive_access().signal_hand.clone();
    let mm = current_user_mm();

    // 把旧的信号处理行为写进用户空间
    if !old_action.is_null() {
        let prev_action = signal_hand.exclusive_access().action(table_idx);
        if !try_translated_write(&mm, old_action, prev_action) {
            return EFAULT.as_isize();
        }
    }

    // 仅查询
    if action.is_null() {
        return 0;
    }

    // 修改tcb的信号处理行为
    let new_action = {
        if let Some(act) = try_translated_read(&mm, action) {
            act
        } else {
            return EFAULT.as_isize();
        }
    };
    signal_hand
        .exclusive_access()
        .set_action(table_idx, new_action);

    0
}
