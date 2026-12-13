use super::*;

pub fn sys_getcwd(buf: *mut u8, size: usize) -> isize {
    let mm = current_user_mm();
    let path = current_pwd().get_full_path();

    let path_bytes = path.as_bytes();
    if path_bytes.len() + 1 > size {
        return ENAMETOOLONG.as_isize();
    }
    let Some(mut user_buf) = crate::mm::translated_user_buffer_mut(&mm, buf, size) else {
        return EFAULT.as_isize();
    };
    let mut current_offset = 0;
    let mut path_vec = path_bytes.to_vec();
    path_vec.push(0);
    for buffer in user_buf.buffers.iter_mut() {
        let copy_len = buffer.len().min(path_vec.len() - current_offset);
        buffer[..copy_len].copy_from_slice(&path_vec[current_offset..current_offset + copy_len]);
        current_offset += copy_len;
        if current_offset == path_vec.len() {
            break;
        }
    }
    path_bytes.len() as isize
}
