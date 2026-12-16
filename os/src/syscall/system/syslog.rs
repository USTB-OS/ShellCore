use super::*;

pub fn sys_syslog(action: usize, buf: usize, len: usize) -> isize {
    const READ_ALL: usize = 3;
    const SIZE_BUFFER: usize = 10;

    match action {
        SIZE_BUFFER => crate::console::LOG_CAPACITY as isize,
        READ_ALL => {
            if current_task().unwrap().cred().exclusive_access().euid() != 0 {
                return EPERM.as_isize();
            }
            if buf == 0 || (len as i32) < 0 {
                return EINVAL.as_isize();
            }
            // Release the log lock before touching potentially faulting user pages.
            let bytes = crate::console::log_tail(len as u32 as usize);
            if bytes.is_empty() {
                return 0;
            }
            let Ok(mut dst) = crate::mm::pin_user_writable(&current_user_mm(), buf as *mut u8, bytes.len()) else {
                return EFAULT.as_isize();
            };
            dst.write(&bytes);
            bytes.len() as isize
        }
        _ => ENOSYS.as_isize(),
    }
}
