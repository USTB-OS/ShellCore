use super::*;
use crate::process::timer::*;

mod clock_adjtime;
mod clock_getres;
mod clock_gettime;
mod clock_nanosleep;
mod clock_settime;
mod get_time;
mod nanosleep;
mod setitimer;
mod timer_create;
mod timer_delete;
mod timer_settime;
mod times;

pub use clock_adjtime::sys_clock_adjtime;
pub use clock_getres::sys_clock_getres;
pub use clock_gettime::sys_clock_gettime;
pub use clock_nanosleep::sys_clock_nanosleep;
pub use clock_settime::sys_clock_settime;
pub use get_time::sys_get_time;
pub use nanosleep::sys_nanosleep;
pub use setitimer::sys_setitimer;
pub use timer_create::sys_timer_create;
pub use timer_delete::sys_timer_delete;
pub use timer_settime::sys_timer_settime;
pub use times::sys_times;

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Clone, Copy)]
pub struct Tms {
    pub tms_utime: usize,  // 用户态时间
    pub tms_stime: usize,  // 内核态时间
    pub tms_cutime: usize, // 子进程用户态时间
    pub tms_cstime: usize, // 子进程内核态时间
}

const CLOCK_REALTIME: usize = 0;
const CLOCK_MONOTONIC: usize = 1;
const CLOCK_REALTIME_COARSE: usize = 5;
const CLOCK_MONOTONIC_COARSE: usize = 6;
fn clock_adj_has_invalid_mode_bits(modes: u32) -> bool {
    let allowed = CLOCK_ADJ_ALLOWED_MODES | ADJ_OFFSET_SINGLESHOT | ADJ_OFFSET_SS_READ;
    modes & !allowed != 0
}

fn clock_adj_write_status(old_status: i32, new_status: i32) -> i32 {
    let preserved = old_status & !CLOCK_ADJ_RW_STATUS;
    preserved | (new_status & CLOCK_ADJ_RW_STATUS)
}

fn clock_adj_result_from_status(status: i32) -> isize {
    if status & STA_UNSYNC != 0 {
        TIME_ERROR
    } else {
        TIME_OK
    }
}

pub(super) fn current_wallclock_ns() -> i64 {
    crate::timer::current_realtime_ns()
}

fn timespec_to_ns(ts: &TimeSpec) -> Option<usize> {
    ts.tv_sec
        .checked_mul(1_000_000_000)
        .and_then(|sec_ns| sec_ns.checked_add(ts.tv_nsec))
}

fn ns_to_timespec(ns: usize) -> TimeSpec {
    TimeSpec {
        tv_sec: ns / 1_000_000_000,
        tv_nsec: ns % 1_000_000_000,
    }
}

fn clock_now_ns(clock_id: usize) -> usize {
    match clock_id {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE => current_wallclock_ns() as usize,
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_COARSE | _ => monotonic_now_ns(),
    }
}

fn monotonic_now_ns() -> usize {
    get_time_us().saturating_mul(1_000)
}

/// nanosleep 核心实现：忙等 + 信号中断检测
fn nanosleep_impl(req: &TimeSpec, rem: *mut TimeSpec) -> isize {
    let start_ns = clock_now_ns(CLOCK_MONOTONIC);
    let mm = current_user_mm();

    let duration_ns = if let Some(ns) = timespec_to_ns(req) {
        ns
    } else {
        return EINVAL.as_isize();
    };
    let deadline_ns = start_ns.saturating_add(duration_ns);

    info!(
        "[SLEEP-IN] PID {} start_ns: {}, duration_ns: {}",
        current_task().unwrap().getpid(),
        start_ns,
        duration_ns
    );
    while clock_now_ns(CLOCK_MONOTONIC) < deadline_ns {
        //   1. 检查是否有未屏蔽的信号到来
        let task = current_task().unwrap();
        let (raw, blocked) = task.pending_and_mask();
        let pending = raw.bits() & !blocked.bits();
        drop(task);

        if pending != 0 {
            //   2. 如果有信号，必须提早醒来 (Interrupted system call)
            // 计算还剩下多少时间没睡完
            let now_ns = clock_now_ns(CLOCK_MONOTONIC);
            let rem_ns = deadline_ns.saturating_sub(now_ns);

            // 如果用户传入了 rem 指针，把剩下的时间写进去
            if rem as usize != 0 {
                if write_user(&mm, rem, ns_to_timespec(rem_ns)).is_err() {
                    return EFAULT.as_isize();
                }
            }

            //   3. 返回 -EINTR (-4)，触发外层的 trap_handler 调用 handle_signals
            return EINTR.as_isize();
        }

        // 没有信号，阻塞到睡眠队列，等待调度器按时间戳唤醒
        crate::process::sleep_current_until(deadline_ns);
    }

    // 正常睡醒，返回 0
    0
}
