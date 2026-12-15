use super::{get_real_time_ns, get_time_us};
use lazy_static::lazy_static;
use spin::Mutex;

pub const CLOCK_REALTIME: usize = 0;
pub const CLOCK_MONOTONIC: usize = 1;
pub const CLOCK_REALTIME_COARSE: usize = 5;
pub const CLOCK_MONOTONIC_COARSE: usize = 6;

pub fn monotonic_now_ns() -> usize {
    get_time_us().saturating_mul(1_000)
}

pub fn clock_now_ns(id: usize) -> Option<usize> {
    match id {
        CLOCK_REALTIME | CLOCK_REALTIME_COARSE => Some(current_realtime_ns() as usize),
        CLOCK_MONOTONIC | CLOCK_MONOTONIC_COARSE => Some(monotonic_now_ns()),
        _ => None,
    }
}

/// 当前实现接受的 `Timex.modes` 位定义。
pub const ADJ_OFFSET: u32 = 0x0001;
pub const ADJ_FREQUENCY: u32 = 0x0002;
pub const ADJ_MAXERROR: u32 = 0x0004;
pub const ADJ_ESTERROR: u32 = 0x0008;
pub const ADJ_STATUS: u32 = 0x0010;
pub const ADJ_TIMECONST: u32 = 0x0020;
pub const ADJ_TAI: u32 = 0x0080;
pub const ADJ_SETOFFSET: u32 = 0x0100;
pub const ADJ_MICRO: u32 = 0x1000;
pub const ADJ_NANO: u32 = 0x2000;
pub const ADJ_TICK: u32 = 0x4000;
pub const ADJ_OFFSET_SINGLESHOT: u32 = 0x8001;
pub const ADJ_OFFSET_SS_READ: u32 = 0xa001;

/// `Timex.status` 中对用户态开放的状态位定义。
pub const STA_PLL: i32 = 0x0001;
pub const STA_PPSFREQ: i32 = 0x0002;
pub const STA_PPSTIME: i32 = 0x0004;
pub const STA_FLL: i32 = 0x0008;
pub const STA_INS: i32 = 0x0010;
pub const STA_DEL: i32 = 0x0020;
pub const STA_UNSYNC: i32 = 0x0040;
pub const STA_FREQHOLD: i32 = 0x0080;
pub const STA_PPSSIGNAL: i32 = 0x0100;
pub const STA_PPSJITTER: i32 = 0x0200;
pub const STA_PPSWANDER: i32 = 0x0400;
pub const STA_PPSERROR: i32 = 0x0800;
pub const STA_CLOCKERR: i32 = 0x1000;
pub const STA_NANO: i32 = 0x2000;
pub const STA_MODE: i32 = 0x4000;
pub const STA_CLK: i32 = 0x8000;

/// `clock_adjtime` 成功且时钟被视为已同步时返回的状态码。
pub const TIME_OK: isize = 0;
/// `clock_adjtime` 成功但时钟仍处于未同步状态时返回的状态码。
pub const TIME_ERROR: isize = 5;

/// 当前内核允许通过 `Timex.modes` 提交的 mode 集合。
pub const CLOCK_ADJ_ALLOWED_MODES: u32 = ADJ_OFFSET
    | ADJ_FREQUENCY
    | ADJ_MAXERROR
    | ADJ_ESTERROR
    | ADJ_STATUS
    | ADJ_TIMECONST
    | ADJ_TAI
    | ADJ_SETOFFSET
    | ADJ_MICRO
    | ADJ_NANO
    | ADJ_TICK;

/// 用户态通过 `ADJ_STATUS` 允许写入的状态位集合。
pub const CLOCK_ADJ_RW_STATUS: i32 = STA_PLL
    | STA_PPSFREQ
    | STA_PPSTIME
    | STA_FLL
    | STA_INS
    | STA_DEL
    | STA_UNSYNC
    | STA_FREQHOLD
    | STA_MODE;

/// 当前实现能够识别的全部状态位集合。
pub const CLOCK_ADJ_VALID_STATUS: i32 = CLOCK_ADJ_RW_STATUS
    | STA_PPSSIGNAL
    | STA_PPSJITTER
    | STA_PPSWANDER
    | STA_PPSERROR
    | STA_CLOCKERR
    | STA_NANO
    | STA_CLK;

lazy_static! {
    /// 软件时钟校准层共享使用的 `clock_adjtime` 状态。
    pub static ref CLOCK_ADJ_STATE: Mutex<ClockAdjState> = Mutex::new(ClockAdjState::default());
    /// 叠加在平台 realtime 时钟之上的软件偏移量，单位为纳秒。
    // Keep the offset wider than the userspace timespec range. A corrupt RTC
    // can be more than i64::MAX nanoseconds away from the requested time.
    pub static ref CLOCK_REALTIME_OFFSET_NS: Mutex<i128> = Mutex::new(0);
}

/// Read the user-visible realtime clock.
///
/// The platform RTC remains the source of truth on every read.  In particular,
/// RISC-V `virt` must keep using the Goldfish RTC instead of taking one RTC
/// snapshot and advancing it with the architectural timer counter.
pub fn current_realtime_ns() -> i64 {
    let ns = (get_real_time_ns() as i128).saturating_add(*CLOCK_REALTIME_OFFSET_NS.lock());
    ns.clamp(0, i64::MAX as i128) as i64
}

/// 当前 `clock_adjtime` 实现依赖的内核侧状态。
#[derive(Debug, Clone, Copy)]
pub struct ClockAdjState {
    /// 保存的相位偏移状态。
    pub offset: i64,
    /// 保存的频率修正状态。
    pub freq: i64,
    /// 保存的最大误差估计。
    pub maxerror: i64,
    /// 保存的估计误差。
    pub esterror: i64,
    /// 通过 `Timex.status` 对外暴露的当前状态位。
    pub status: i32,
    /// 保存的 PLL/FLL 时间常数。
    pub constant: i64,
    /// 保存的 tick 参数。
    pub tick: i64,
    /// 保存的 TAI-UTC 偏移。
    pub tai: i32,
    /// 当前接口是否处于纳秒模式。
    pub is_nano: bool,
    /// 通过 `ADJ_OFFSET_SINGLESHOT` 记录的待处理单次偏移。
    pub pending_single_shot: i64,
}

impl Default for ClockAdjState {
    fn default() -> Self {
        Self {
            offset: 0,
            freq: 0,
            maxerror: 0,
            esterror: 0,
            status: STA_UNSYNC,
            constant: 0,
            tick: 10_000,
            tai: 0,
            is_nano: false,
            pending_single_shot: 0,
        }
    }
}

/// 获取用户态可见的墙钟时间（秒），计入 CLOCK_REALTIME_OFFSET_NS 偏移
pub fn current_wallclock_sec() -> usize {
    (current_realtime_ns() as usize) / 1_000_000_000
}
