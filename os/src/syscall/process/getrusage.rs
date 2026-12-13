use super::*;

pub fn sys_getrusage(who: i32, usage_ptr: *mut Rusage) -> isize {
    // 常见的 who 参数定义：
    const RUSAGE_SELF: i32 = 0; // 请求当前进程的资源使用情况
    const RUSAGE_CHILDREN: i32 = -1; // 请求那些已经被回收的子进程的资源使用情况
    const RUSAGE_THREAD: i32 = 1; // 请求当前线程的资源使用情况
                                  // 参数校验
    if who != RUSAGE_SELF && who != RUSAGE_CHILDREN && who != RUSAGE_THREAD {
        return EINVAL.as_isize();
    }
    if usage_ptr as usize == 0 {
        return EFAULT.as_isize();
    }
    let mm = current_user_mm();
    let elapsed_us = if who == RUSAGE_CHILDREN {
        0
    } else {
        let task = current_task().unwrap();
        let start_time = task.inner_exclusive_access().start_time as usize;
        get_time_us().saturating_sub(start_time)
    };
    let usage = Rusage {
        ru_utime: TimeVal {
            sec: elapsed_us / 1_000_000,
            usec: elapsed_us % 1_000_000,
        },
        ..Default::default()
    };
    if try_translated_write(&mm, usage_ptr, usage) {
        0
    } else {
        EFAULT.as_isize()
    }
}
