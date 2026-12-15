use super::*;
use crate::process::child_wait::WaitTarget;

pub fn sys_wait4(pid: i32, exit_code_ptr: *mut i32, options: usize) -> isize {
    let task = current_task().unwrap();
    let target = match pid {
        -1 => WaitTarget::Any,
        0 => WaitTarget::Group(task.pgid()),
        i32::MIN => return ESRCH.as_isize(),
        n if n > 0 => WaitTarget::Pid(n as usize),
        n => WaitTarget::Group((-n) as usize),
    };
    task.wait_child(target, options & WNOHANG as usize != 0, false, |event| {
        let Some(event) = event else { return Ok(()) };
        if exit_code_ptr.is_null() {
            return Ok(());
        }
        let status = if event.code >= 0 {
            (event.code & 0xff) << 8
        } else {
            let signal = event.code.wrapping_neg();
            (signal & 0x7f)
                | if matches!(signal, 4 | 5 | 6 | 8 | 11 | 24 | 25 | 31) {
                    0x80
                } else {
                    0
                }
        };
        write_user(&current_user_mm(), exit_code_ptr, status)
    })
    .map_or_else(|e| e.as_isize(), |pid| pid as isize)
}
