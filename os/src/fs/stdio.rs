//!Stdin & Stdout
use crate::fs::OpenFlags;
use alloc::vec::Vec;
use crate::fs::{PollEvents, PollQueue};
use crate::syscall::errno::Errno;
use super::File;
use crate::mm::UserBuffer;
use crate::console::{console_peek_char, console_read_char, echo_if_enabled};
use crate::task::suspend_current_and_run_next;
use lazy_static::*;
use crate::sync::{MPSafeCell, WaitQueue};
use alloc::sync::Arc;

lazy_static! {
    static ref STDIN_BUFFERED_CHAR: MPSafeCell<Option<u8>> = MPSafeCell::new(None);
}

/// stdin file for getting chars from console
pub struct Stdin;

/// stdout file for putting chars to console
pub struct Stdout;
/// stderr file for putting chars to console
pub struct Stderr;
impl File for Stdin {
    fn readable(&self) -> bool {
        true
    }

    fn poll(&self, interests: PollEvents) -> PollEvents {
        if !interests.contains(PollEvents::IN) {
            return PollEvents::empty();
        }
        let mut buffered = STDIN_BUFFERED_CHAR.exclusive_access();
        if buffered.is_none() {
            *buffered = console_peek_char();
        }
        interests.ready(buffered.is_some(), false)
    }

    fn poll_wait_queues(&self, _interests: PollEvents) -> Vec<PollQueue> {
        alloc::vec![crate::console::console_input_wait_queue()]
    }

    fn writable(&self) -> bool {
        false
    }
    fn read(&self, user_buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> {
        if user_buf.len() == 0 { return Ok(0); }
        let ch = loop {
            crate::console::note_stdin_reader();
            // Ctrl-C is process-directed and therefore lives in the shared
            // pending set. Check both shared and thread-local pending signals.
            if crate::process::check_pending_signal() {
                return Err(Errno::EINTR);
            }

            // 优先使用 poll() 时已缓冲的字符（此时需要补回显）
            if let Some(ch) = STDIN_BUFFERED_CHAR.exclusive_access().take() {
                if crate::console::process_line_discipline(ch) {
                    continue; // Ctrl-C 等控制字符已被消费并发信号，继续等待输入
                }
                echo_if_enabled(ch);
                break ch;
            }

            // 读取并回显单个字符（ICRNL 转换 + ECHO 回显在 console 层完成）
            if let Some(ch) = console_read_char() {
                break ch;
            }
            if nonblock { return Err(Errno::EAGAIN); }
            suspend_current_and_run_next();
        };

        let mut count = 0;
        for byte_ref in user_buf.into_iter() {
            unsafe {
                *byte_ref = ch as u8;
            }
            count += 1;
            break; // 目前只读取 1 byte 以匹配忙等待逻辑
        }
        Ok(count)
    
    }

    fn write(&self, _user_buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        Err(Errno::EBADF)
    }

    fn get_stat(&self) -> super::Stat {
        super::Stat {
            mode: 0o020000,
            blksize: 4096,
            ..Default::default()
        }
    }
}

impl File for Stdout {
    fn readable(&self) -> bool {
        false
    }
    fn writable(&self) -> bool {
        true
    }
    fn read(&self, _user_buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        Err(Errno::EBADF)
    }
    fn write(&self, user_buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        // Keep one write(2) contiguous on the physical console.  The UART
        // driver serializes individual characters, but that still lets output
        // from concurrent processes interleave at character granularity.
        // Use the same lock as kernel print!/println! so all console sources
        // share one serialization boundary.
        let _console_lock = crate::console::CONSOLE_LOCK.exclusive_access();
        for buffer in user_buf.segments() {
            for &b in buffer.iter() {
                crate::arch::sbi::console_putchar(b as usize);
            }
        }
        Ok(user_buf.len())
    }
    fn get_stat(&self) -> super::Stat {
        super::Stat {
            mode: 0o020000,
            blksize: 4096,
            ..Default::default()
        }
    }
}

impl File for Stderr {
    fn readable(&self) -> bool {
        false
    }
    fn writable(&self) -> bool {
        true
    }
    fn read(&self, _user_buf: UserBuffer, _nonblock: bool) -> Result<usize, Errno> {
        Err(Errno::EBADF)
    }
    fn write(&self, user_buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        // stderr is the same physical console as stdout.  Lock the whole
        // syscall, including all page-spanning UserBuffer segments.
        let _console_lock = crate::console::CONSOLE_LOCK.exclusive_access();
        for buffer in user_buf.segments() {
            for &b in buffer.iter() {
                crate::arch::sbi::console_putchar(b as usize);
            }
        }
        Ok(user_buf.len())
    }
    fn get_stat(&self) -> super::Stat {
        super::Stat {
            mode: 0o020000,
            blksize: 4096,
            ..Default::default()
        }
    }
}
