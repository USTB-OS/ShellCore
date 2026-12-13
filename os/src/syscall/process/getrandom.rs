use super::*;

pub fn sys_getrandom(buf: *mut u8, len: usize, _flags: u32) -> isize {
    let mm = current_user_mm();
    let mut user_buf = crate::mm::translated_byte_buffer_mut(&mm, buf, len);
    const LCG_MULTIPLIER: usize = 25_214_903_917;
    const LCG_MASK: usize = (1usize << 48) - 1;

    for (i, buf) in user_buf.iter_mut().enumerate() {
        let seed = get_timer_ticks()
            .wrapping_add(buf.as_ptr() as usize)
            .wrapping_add(i);
        // 类LGC算法，时间滴答作种
        let mixed = LCG_MULTIPLIER.wrapping_mul(seed) & LCG_MASK;
        buf[0] = (mixed >> (8 * (i % 6))) as u8;
    }
    len as isize
}
