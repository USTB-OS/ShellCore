//! 终端输入、行规程和前台进程组。
use crate::arch::sbi::console_getchar;
use crate::console::print;
use crate::sync::{MPSafeCell, WaitQueue};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};

use lazy_static::*;

lazy_static! {
    /// 串口输入缓冲：内核控制台 worker 主动轮询填入，
    /// read() 从这里取字符（避免输入只在有人 read 时才被消费）。
    static ref INPUT_BUFFER: MPSafeCell<VecDeque<u8>> = MPSafeCell::new(VecDeque::new());
    /// 最近一次读取 stdin 的用户进程组（Ctrl-C 无 TIOCSPGRP 时的回退目标）
    static ref LAST_STDIN_READER_PGRP: AtomicUsize = AtomicUsize::new(0);
    /// 等待终端输入队列，阻塞在终端读和 poll 的任务在此等待
    static ref INPUT_WAITERS: Arc<MPSafeCell<WaitQueue>> =
        Arc::new(MPSafeCell::new(WaitQueue::new()));
}

pub fn input_wait_queue() -> Arc<MPSafeCell<WaitQueue>> {
    INPUT_WAITERS.clone()
}

// ---------- 终端行规程（tty line discipline）----------
// 标志位与 Linux asm-generic/termbits.h 保持一致
pub const ICRNL: u32 = 0o000400; // c_iflag：把回车(CR)转换为换行(NL)
pub const ISIG: u32 = 0o000001; // c_lflag：允许终端产生信号(如 Ctrl-C)
pub const ICANON: u32 = 0o000002; // c_lflag：规范模式（行缓冲）
pub const ECHO: u32 = 0o000010; // c_lflag：回显输入字符

#[derive(Clone, Copy)]
pub struct ConsoleTermios {
    pub c_iflag: u32,
    pub c_oflag: u32,
    pub c_cflag: u32,
    pub c_lflag: u32,
    pub c_line: u8,
    pub c_cc: [u8; 19],
}

lazy_static! {
    /// 全局终端属性，TCGETS/TCSETS 读写它，输入读取时据此回显。
    static ref CONSOLE_TERMIOS: MPSafeCell<ConsoleTermios> = MPSafeCell::new(ConsoleTermios {
        c_iflag: 0o012402,
        c_oflag: 0o000005,
        c_cflag: 0o002277,
        c_lflag: 0o0105011, // 默认包含 ISIG|ICANON|ECHO 等
        c_line: 0,
        c_cc: {
            let mut cc = [0u8; 19];
            cc[0] = 3;    // VINTR  = Ctrl-C
            cc[1] = 28;   // VQUIT  = Ctrl-\
            cc[2] = 127;  // VERASE = DEL
            cc[4] = 4;    // VEOF   = Ctrl-D
            cc
        },
    });
}

pub fn get_termios() -> ConsoleTermios {
    *CONSOLE_TERMIOS.exclusive_access()
}

pub fn set_termios(t: ConsoleTermios) {
    *CONSOLE_TERMIOS.exclusive_access() = t;
}

/// 向 TTY 前台进程组发送中断信号（Ctrl-C / Ctrl-\）。
/// 优先使用 ioctl(TIOCSPGRP) 设置的前台进程组；未设置时退化为当前读终端进程的进程组。
fn tty_send_sigint() {
    let fg = tty_foreground_pgrp();
    let fallback_pgid = LAST_STDIN_READER_PGRP.load(Ordering::Relaxed);
    let target_pgid = if fg == 0 { fallback_pgid } else { fg as usize };
    if target_pgid == 0 {
        return;
    }

    crate::process::signal::interrupt_group(target_pgid);
}

/// 记录当前正在读终端的用户进程组，供 Ctrl-C 回退使用
pub fn note_stdin_reader() {
    if let Some(task) = crate::process::current_task() {
        let pgid = task.pgid();
        LAST_STDIN_READER_PGRP.store(pgid, Ordering::Relaxed);
    }
}

/// 把单个字符回显到控制台
fn echo_char(ch: u8) {
    match ch {
        b'\r' | b'\n' => print(format_args!("\r\n")),
        0x7f | 0x08 => print(format_args!("\x08 \x08")), // 退格：光标左移、清空、再左移
        c if (0x20..=0x7e).contains(&c) => print(format_args!("{}", c as char)),
        _ => {} // 其他控制字符不回显
    }
}

/// 行规程处理：识别 ISIG 控制字符（Ctrl-C 等）。
/// 返回 true 表示字符已被行规程消费，不应再返回给用户。
fn process_line_discipline(ch: u8) -> bool {
    let (isig, vintr) = {
        let t = CONSOLE_TERMIOS.exclusive_access();
        ((t.c_lflag & ISIG) != 0, t.c_cc[0])
    };
    if isig && ch == vintr {
        tty_send_sigint();
        return true;
    }
    false
}

/// 若行规程开启了 ECHO，则把字符回显到控制台。
/// 用于处理 poll/select 时已缓冲、随后才被 read 取走的字符。
fn echo_if_enabled(ch: u8) {
    if (CONSOLE_TERMIOS.exclusive_access().c_lflag & ECHO) != 0 {
        echo_char(ch);
    }
}

/// poll 只查询可读性，回显在实际消费时发生。
pub fn readable() -> bool {
    if INPUT_BUFFER.exclusive_access().is_empty() {
        poll_input();
    }
    !INPUT_BUFFER.exclusive_access().is_empty()
}

pub fn read_char() -> Option<u8> {
    if !readable() {
        return None;
    }
    let ch = INPUT_BUFFER.exclusive_access().pop_front()?;
    echo_if_enabled(ch);
    Some(ch)
}

/// 将串口输入按读取顺序交给行规程，worker、poll 和 read 共享同一队列。
pub fn poll_input() {
    static POLLING: spin::Mutex<()> = spin::Mutex::new(());
    let Some(_guard) = POLLING.try_lock() else {
        return;
    };
    let mut received = false;
    loop {
        let raw = console_getchar();
        if raw == 0 || raw == usize::MAX {
            break;
        }
        let mut ch = raw as u8;
        let icrnl = (CONSOLE_TERMIOS.exclusive_access().c_iflag & ICRNL) != 0;
        if icrnl && ch == b'\r' {
            ch = b'\n';
        }
        if process_line_discipline(ch) {
            continue; // ^C 等已被消费并发信号
        }
        INPUT_BUFFER.exclusive_access().push_back(ch);
        received = true;
    }
    if received {
        crate::process::scheduler::wait::wake_up_all(&INPUT_WAITERS);
    }
}

/// TTY 前台进程组 ID（用于 TIOCGPGRP / TIOCSPGRP）
/// 初始值为 0，表示尚未设置
static TTY_FOREGROUND_PGRP: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);

/// 读取 TTY 前台进程组（0 表示尚未设置）
pub fn tty_foreground_pgrp() -> i32 {
    TTY_FOREGROUND_PGRP.load(core::sync::atomic::Ordering::Relaxed)
}

/// 设置 TTY 前台进程组
pub fn set_tty_foreground_pgrp(pgid: i32) {
    TTY_FOREGROUND_PGRP.store(pgid, core::sync::atomic::Ordering::Relaxed);
}
