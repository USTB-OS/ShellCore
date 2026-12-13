use super::*;

pub fn sys_mprotect(start: usize, len: usize, prot: usize) -> isize {
    if start % PAGE_SIZE != 0 {
        return EINVAL.as_isize();
    }
    if len == 0 {
        return 0;
    }
    if start
        .checked_add(len)
        .map_or(true, |end| end >= USER_APP_MAX_SIZE)
    {
        return ENOMEM.as_isize();
    }

    let Some(mmap_prot) = mmap::MMapProt::from_bits(prot as i32) else {
        return EINVAL.as_isize();
    };

    let task = current_task().unwrap();
    let Some(mm) = task.inner_exclusive_access().mm.as_ref().cloned() else {
        return EINVAL.as_isize();
    };
    let result = mm.mprotect(start, len, mmap_prot);
    match result {
        Ok(()) => {
            #[cfg(target_arch = "loongarch64")]
            unsafe {
                core::arch::asm!("ibar 0");
            }
            0
        }
        Err(errno) => errno,
    }
}
