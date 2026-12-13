use super::*;

/// 查询RISC-V硬件属性。
pub fn sys_riscv_hwprobe(
    pairs: *mut RiscvHwprobe,
    pair_count: usize,
    cpusetsize: usize,
    cpus: *const u8,
    flags: u32,
) -> isize {
    // 简化实现不支持RISCV_HWPROBE_WHICH_CPUS及其他扩展标志。
    if flags != 0 {
        return EINVAL.as_isize();
    }
    if pair_count != 0 && pairs.is_null() {
        return EFAULT.as_isize();
    }

    let pair_bytes = match pair_count.checked_mul(core::mem::size_of::<RiscvHwprobe>()) {
        Some(size) => size,
        None => return EFAULT.as_isize(),
    };
    if (pairs as usize).checked_add(pair_bytes).is_none() {
        return EFAULT.as_isize();
    }

    let mm = current_user_mm();

    // Linux允许(NULL, 0)表示查询所有在线CPU。若用户显式传入CPU位图，
    // 简化实现只检查该内存可读，所有CPU按同构处理。
    if cpusetsize == 0 {
        if !cpus.is_null() {
            return EINVAL.as_isize();
        }
    } else if cpus.is_null()
        || try_translated_read::<u8>(&mm, cpus).is_none()
        || try_translated_read::<u8>(&mm, unsafe { cpus.add(cpusetsize - 1) }).is_none()
    {
        return EFAULT.as_isize();
    }

    for index in 0..pair_count {
        let pair_ptr =
            (pairs as usize + index * core::mem::size_of::<RiscvHwprobe>()) as *mut RiscvHwprobe;
        let Some(mut pair) = try_translated_read(&mm, pair_ptr as *const RiscvHwprobe) else {
            return EFAULT.as_isize();
        };
        fill_hwprobe_value(&mut pair);
        if !try_translated_write(&mm, pair_ptr, pair) {
            return EFAULT.as_isize();
        }
    }

    0
}
