use super::*;

pub(super) struct StackLayout {
    pub main_entry_point: usize,
    pub phdr_addr: usize,
    pub phnum: usize,
    pub phent: usize,
    pub interp_base: Option<usize>,
}

pub(super) fn build(
    memory_set: &MemorySet,
    mut user_sp: usize,
    args: &[String],
    envs: &[String],
    layout: StackLayout,
) -> Result<(usize, usize), isize> {
    let StackLayout {
        main_entry_point,
        phdr_addr,
        phnum,
        phent,
        interp_base,
    } = layout;
    const AT_BASE: usize = 7;
    const AT_PHDR: usize = 3;
    const AT_PHENT: usize = 4;
    const AT_PHNUM: usize = 5;
    const AT_PAGESZ: usize = 6;
    const AT_ENTRY: usize = 9;
    const AT_HWCAP: usize = 16;
    const AT_RANDOM: usize = 25;

    fn push_strings(
        mm: &MemorySet,
        sp: &mut usize,
        strings: &[String],
    ) -> Result<Vec<usize>, isize> {
        let mut ptrs = Vec::with_capacity(strings.len());
        for s in strings {
            *sp -= s.len() + 1;
            let mut dst =
                pin_user_writable(mm, *sp as *mut u8, s.len() + 1).map_err(|e| e.as_isize())?;
            dst.write(s.as_bytes());
            let nul = dst
                .segments_mut()
                .next_back()
                .and_then(|segment| segment.last_mut())
                .ok_or(Errno::EFAULT.as_isize())?;
            *nul = 0;
            ptrs.push(*sp);
        }
        Ok(ptrs)
    }

    let argv_ptrs = push_strings(memory_set, &mut user_sp, args)?;
    let envp_ptrs = push_strings(memory_set, &mut user_sp, envs)?;

    user_sp -= 16;
    let random_at = user_sp;
    write_user(memory_set, random_at as *mut [u8; 16], [0x23; 16]).map_err(|e| e.as_isize())?;
    user_sp -= user_sp % core::mem::size_of::<usize>();

    let mut auxv = vec![
        (AT_PHDR, phdr_addr),
        (AT_PHENT, phent),
        (AT_PHNUM, phnum),
        (AT_PAGESZ, PAGE_SIZE),
        (AT_ENTRY, main_entry_point),
        (AT_HWCAP, crate::arch::cpuinfo::elf_hwcap()),
        (AT_RANDOM, random_at),
    ];

    if let Some(base) = interp_base {
        auxv.push((AT_BASE, base));
    }
    auxv.push((0, 0));

    let word_size = core::mem::size_of::<usize>();
    let metadata_size =
        (auxv.len() * 2 + envp_ptrs.len() + 1 + argv_ptrs.len() + 1 + 1) * word_size;
    user_sp -= (user_sp - metadata_size) % 16;

    for (id, value) in auxv.iter().rev() {
        user_sp -= word_size;
        write_user(memory_set, user_sp as *mut usize, *value).map_err(|e| e.as_isize())?;
        user_sp -= word_size;
        write_user(memory_set, user_sp as *mut usize, *id).map_err(|e| e.as_isize())?;
    }

    user_sp -= word_size;
    write_user(memory_set, user_sp as *mut usize, 0usize).map_err(|e| e.as_isize())?;
    for env_ptr in envp_ptrs.iter().rev() {
        user_sp -= word_size;
        write_user(memory_set, user_sp as *mut usize, *env_ptr).map_err(|e| e.as_isize())?;
    }

    user_sp -= word_size;
    write_user(memory_set, user_sp as *mut usize, 0usize).map_err(|e| e.as_isize())?;
    for arg_ptr in argv_ptrs.iter().rev() {
        user_sp -= word_size;
        write_user(memory_set, user_sp as *mut usize, *arg_ptr).map_err(|e| e.as_isize())?;
    }
    let argv_base = user_sp;
    user_sp -= word_size;
    write_user(memory_set, user_sp as *mut usize, args.len()).map_err(|e| e.as_isize())?;

    Ok((user_sp, argv_base))
}
