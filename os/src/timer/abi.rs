/// clock/time 相关系统调用使用的绝对时间 ABI 结构。
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy, Debug)]
pub struct TimeSpec {
    /// 秒部分，通常表示自某个时间原点以来的整秒数。
    pub tv_sec: usize,
    /// 纳秒部分，必须落在 [0, 1_000_000_000) 范围内。
    pub tv_nsec: usize,
}

/// timeval 风格的用户态 ABI 结构。
#[repr(C)]
#[derive(
    zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy, Default,
)]
pub struct TimeVal {
    /// 秒部分。
    pub sec: usize,
    /// 微秒部分。
    pub usec: usize,
}

/// `Timex` 内嵌的时间载荷。
///
/// 第二个字段为了兼容 Linux ABI，仍保留 `tv_usec` 这个历史名字。
/// 当时钟处于纳秒模式时，这个槽位里存放的是纳秒，而不是微秒。
#[repr(C)]
#[derive(
    zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy, Default,
)]
pub struct TimexTimeVal {
    /// 调整时间或设置偏移时使用的秒部分。
    pub tv_sec: i64,
    /// 微秒模式下表示微秒，纳秒模式下表示纳秒。
    pub tv_usec: i64,
}

/// `clock_adjtime`/`adjtimex` 使用的 Linux 兼容 `timex` ABI。
#[repr(C)]
#[derive(
    zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy, Default,
)]
pub struct Timex {
    /// 位掩码，指定本次调用要把哪些字段当作输入来处理。
    pub modes: u32,
    pub _pad0: u32,
    /// 请求设置或内核回填的时钟偏移值。
    pub offset: i64,
    /// 请求设置或内核回填的频率调整值。
    pub freq: i64,
    /// 内核维护的最大误差估计。
    pub maxerror: i64,
    /// 当前误差估计值。
    pub esterror: i64,
    /// 时钟状态位，例如同步状态、分辨率模式等。
    pub status: i32,
    pub _pad1: u32,
    /// PLL/FLL 的时间常数。
    pub constant: i64,
    /// 时钟精度，按当前模式以纳秒或微秒表示。
    pub precision: i64,
    /// 时钟允许的最大频率容差。
    pub tolerance: i64,
    /// 用于 `ADJ_SETOFFSET` 等操作的辅助时间参数。
    pub time: TimexTimeVal,
    /// tick 长度参数，单位为微秒。
    pub tick: i64,
    /// PPS 相关的频率结果。
    pub ppsfreq: i64,
    /// PPS 抖动估计值。
    pub jitter: i64,
    /// PPS 间隔移位参数。
    pub shift: i32,
    pub _pad2: u32,
    /// PPS 稳定性估计值。
    pub stabil: i64,
    /// PPS 抖动事件计数。
    pub jitcnt: i64,
    /// PPS 校准区间计数。
    pub calcnt: i64,
    /// PPS 错误计数。
    pub errcnt: i64,
    /// PPS 稳定性事件计数。
    pub stbcnt: i64,
    /// 当前的 TAI-UTC 偏移。
    pub tai: i32,
    pub _pad3: [i32; 11],
}

/// `setitimer` 一类系统调用使用的区间定时器 ABI。
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Debug, Clone, Copy)]
pub struct ITimerVal {
    /// 定时器触发后的重装周期。
    pub it_interval: TimeVal,
    /// 距离下一次触发还剩余的时间。
    pub it_value: TimeVal,
}

/// RTC 相关 ioctl 使用的日历时间表示。
#[derive(zerocopy::IntoBytes, zerocopy::Immutable)]
#[repr(C)]
pub struct RtcTime {
    /// 当前分钟内的秒，范围 [0, 59]。
    pub tm_sec: i32,
    /// 当前小时内的分，范围 [0, 59]。
    pub tm_min: i32,
    /// 当天中的小时，范围 [0, 23]。
    pub tm_hour: i32,
    /// 一个月中的第几天，范围 [1, 31]。
    pub tm_mday: i32,
    /// 月份，从一月开始计数，范围 [0, 11]。
    pub tm_mon: i32,
    /// 自 1900 年以来经过的年数。
    pub tm_year: i32,
    /// 星期几，从周日开始计数，范围 [0, 6]。
    pub tm_wday: i32,
    /// 一年中的第几天，从 1 月 1 日开始计数，范围 [0, 365]。
    pub tm_yday: i32,
    /// 夏令时标志。
    pub tm_isdst: i32,
}

impl TimeSpec {
    pub fn to_ns(self) -> Option<u128> {
        if self.tv_nsec >= 1_000_000_000 {
            return None;
        }
        Some(self.tv_sec as u128 * 1_000_000_000 + self.tv_nsec as u128)
    }

    pub fn checked_ns(self) -> Option<usize> {
        self.to_ns()?.try_into().ok()
    }

    pub fn from_ns(ns: u128) -> Self {
        Self {
            tv_sec: (ns / 1_000_000_000).min(usize::MAX as u128) as usize,
            tv_nsec: (ns % 1_000_000_000) as usize,
        }
    }
}
