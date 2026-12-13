use super::*;

pub fn sys_getcwd(buf: *mut u8, size: usize) -> isize {
    let mm = current_user_mm();
    let mut path = current_pwd().get_full_path();

    let len = path.len();
    if len + 1 > size {
        return ENAMETOOLONG.as_isize();
    }
    let Ok(mut user_buf) = crate::mm::pin_user_writable(&mm, buf, size) else {
        return EFAULT.as_isize();
    };
    path.push('\0');
    user_buf.write(path.as_bytes());
    len as isize
}
