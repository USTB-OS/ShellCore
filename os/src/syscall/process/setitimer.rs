use super::*;

pub fn sys_setitimer(which: usize, new_value: usize, old_value: usize) -> isize {
    if which != 0 {
        return EINVAL.as_isize();
    }

    let task = crate::task::current_task().unwrap();
    let mm = current_user_mm();

    if new_value == 0 {
        return EFAULT.as_isize();
    }
    let new_timer = {
        if let Ok(t) = read_user(&mm, new_value as *const ITimerVal) {
            t
        } else {
            return EFAULT.as_isize();
        }
    };

    let delay_ms = new_timer.it_value.sec * 1000 + new_timer.it_value.usec / 1000;

    let pid = task.getpid();
    let current_ms = get_time_ms();

    let remain_ms = crate::timer::TIMER_MANAGER
        .lock()
        .set_alarm(pid, current_ms, delay_ms);

    if old_value != 0 {
        // 读取修改后写回
        let mut old_timer = {
            if let Ok(t) = read_user(&mm, old_value as *mut ITimerVal) {
                t
            } else {
                return EFAULT.as_isize();
            }
        };

        old_timer.it_value.sec = remain_ms / 1000;
        old_timer.it_value.usec = (remain_ms % 1000) * 1000;
        old_timer.it_interval = TimeVal { sec: 0, usec: 0 };

        if write_user(&mm, old_value as *mut ITimerVal, old_timer).is_err() {
            return EFAULT.as_isize();
        }
    }

    0
}
