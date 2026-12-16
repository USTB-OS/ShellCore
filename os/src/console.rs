//! 内核控制台输出。
use crate::arch::sbi::console_putchar;
use crate::sync::MPSafeCell;
use core::fmt::{self, Write};
use lazy_static::lazy_static;

lazy_static! {
    pub static ref CONSOLE_LOCK: MPSafeCell<()> = MPSafeCell::new(());
}

pub(crate) const LOG_CAPACITY: usize = 16 * 1024;

// Boot messages precede heap initialization. Keep a fixed-size byte ring.
struct KernelLog {
    bytes: [u8; LOG_CAPACITY],
    end: usize,
    len: usize,
}

static LOG: spin::Mutex<KernelLog> = spin::Mutex::new(KernelLog {
    bytes: [0; LOG_CAPACITY],
    end: 0,
    len: 0,
});

impl KernelLog {
    fn append(&mut self, bytes: &[u8]) {
        let bytes = &bytes[bytes.len().saturating_sub(LOG_CAPACITY)..];
        let first = bytes.len().min(LOG_CAPACITY - self.end);
        self.bytes[self.end..self.end + first].copy_from_slice(&bytes[..first]);
        self.bytes[..bytes.len() - first].copy_from_slice(&bytes[first..]);
        self.end = (self.end + bytes.len()) % LOG_CAPACITY;
        self.len = (self.len + bytes.len()).min(LOG_CAPACITY);
    }
}

pub(crate) fn log_tail(limit: usize) -> alloc::vec::Vec<u8> {
    let mut result = alloc::vec::Vec::with_capacity(limit.min(LOG_CAPACITY));
    let log = LOG.lock();
    let len = limit.min(log.len);
    let start = (log.end + LOG_CAPACITY - len) % LOG_CAPACITY;
    let first = len.min(LOG_CAPACITY - start);
    result.extend_from_slice(&log.bytes[start..start + first]);
    result.extend_from_slice(&log.bytes[..len - first]);
    result
}

struct Stdout {
    record: bool,
}

impl Write for Stdout {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.record {
            LOG.lock().append(s.as_bytes());
        }
        for c in s.chars() {
            console_putchar(c as usize);
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments) {
    // 一次格式化输出必须在多核间保持原子性，否则不同 hart 会按字符交错，
    // 不仅无法还原事件顺序，还可能把 PID、系统调用号等字段拼成错误值。
    let _lock = CONSOLE_LOCK.exclusive_access();
    Stdout { record: true }.write_fmt(args).unwrap();
}

/// Terminal echo belongs to the tty, never to the kernel message buffer.
pub(crate) fn echo(args: fmt::Arguments) {
    let _lock = CONSOLE_LOCK.exclusive_access();
    Stdout { record: false }.write_fmt(args).unwrap();
}

#[macro_export]
macro_rules! print {
    ($fmt: literal $(, $($arg: tt)+)?) => {
        $crate::console::print(format_args!($fmt $(, $($arg)+)?))
    }
}

#[macro_export]
macro_rules! println {
    ($fmt: literal $(, $($arg: tt)+)?) => {
        #[allow(unreachable_code)]
        #[cfg(any(board = "virt", board = "visionfive2"))]
        $crate::console::print(format_args!(concat!($fmt, "\n") $(, $($arg)+)?));
        #[cfg(board = "2k1000")]
        $crate::console::print(format_args!(concat!($fmt, "\r\n") $(, $($arg)+)?));
    }
}
