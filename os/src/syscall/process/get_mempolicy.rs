use super::*;

/// Return the effective NUMA memory policy. This kernel currently exposes one
/// memory node, so every address uses node 0 and the default policy.
pub fn sys_get_mempolicy(
    mode: *mut i32,
    nodemask: *mut usize,
    maxnode: usize,
    _addr: usize,
    flags: usize,
) -> isize {
    const MPOL_F_NODE: usize = 1;
    const MPOL_F_ADDR: usize = 2;
    const MPOL_F_MEMS_ALLOWED: usize = 4;
    const VALID_FLAGS: usize = MPOL_F_NODE | MPOL_F_ADDR | MPOL_F_MEMS_ALLOWED;

    if flags & !VALID_FLAGS != 0
        || flags & MPOL_F_MEMS_ALLOWED != 0 && flags != MPOL_F_MEMS_ALLOWED
        || flags & MPOL_F_NODE != 0 && mode.is_null()
    {
        return EINVAL.as_isize();
    }

    let mm = current_user_mm();
    if !mode.is_null() && write_user(&mm, mode, 0i32).is_err() {
        return EFAULT.as_isize();
    }

    if !nodemask.is_null() && maxnode != 0 {
        let word_bits = usize::BITS as usize;
        let words = maxnode.saturating_add(word_bits - 1) / word_bits;
        for index in 0..words {
            let value = if index == 0 { 1usize } else { 0usize };
            if write_user(&mm, unsafe { nodemask.add(index) }, value).is_err() {
                return EFAULT.as_isize();
            }
        }
    }

    0
}
