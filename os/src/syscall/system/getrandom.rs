use super::*;

pub fn sys_getrandom(buf: *mut u8, len: usize, _flags: u32) -> isize {
    let mm = current_user_mm();
    let Ok(mut user_buf) = crate::mm::pin_user_writable(&mm, buf, len) else {
        return EFAULT.as_isize();
    };
    const LCG_MULTIPLIER: usize = 25_214_903_917;
    const LCG_MASK: usize = (1usize << 48) - 1;

    for segment in user_buf.segments_mut() {
        let seed = get_timer_ticks().wrapping_add(segment.as_ptr() as usize);
        for (i, byte) in segment.iter_mut().enumerate() {
            let mixed = LCG_MULTIPLIER.wrapping_mul(seed.wrapping_add(i)) & LCG_MASK;
            *byte = (mixed >> (8 * (i % 6))) as u8;
        }
    }
    len as isize
}
