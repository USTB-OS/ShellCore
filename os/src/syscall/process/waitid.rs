use super::*;
use crate::process::child_wait::WaitTarget;

pub fn sys_waitid(idtype: i32, id: i32, infop: *mut SigInfo, options: i32) -> isize {
    if infop.is_null() {
        return EFAULT.as_isize();
    }
    if options & WEXITED == 0 || options & !(WEXITED | WNOHANG | WNOWAIT) != 0 {
        return EINVAL.as_isize();
    }
    let target = match idtype {
        P_ALL => WaitTarget::Any,
        P_PID => WaitTarget::Pid(id as usize),
        P_PGID => WaitTarget::Group(id as usize),
        _ => return EINVAL.as_isize(),
    };
    current_task()
        .unwrap()
        .wait_child(
            target,
            options & WNOHANG != 0,
            options & WNOWAIT != 0,
            |event| {
                let mut info = SigInfo::default();
                if let Some(event) = event {
                    info.si_pid = event.pid as i32;
                    info.si_signo = SIGCHLD_NUM;
                    info.si_status = event.code.wrapping_abs();
                    info.si_code = match event.code {
                        0.. => CLD_EXITED,
                        -8 | -11 => CLD_DUMPED,
                        _ => CLD_KILLED,
                    };
                }
                write_user(&current_user_mm(), infop, info)
            },
        )
        .map_or_else(|e| e.as_isize(), |_| 0)
}
