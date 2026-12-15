//! ELF parsing, segment mapping and initial user stack layout.

use super::*;

const ELF64_EHDR_SIZE: usize = 64;
const ELF64_PHDR_SIZE: usize = 56;
const ELF_MAX_PROGRAM_HEADERS: usize = 1024;
const ELF_MAX_INTERP_PATH: usize = 4096;

const ELF_ET_EXEC: u16 = 2;
const ELF_ET_DYN: u16 = 3;
const ELF_PT_LOAD: u32 = 1;
const ELF_PT_INTERP: u32 = 3;
const ELF_PT_PHDR: u32 = 6;
const ELF_PF_X: u32 = 1;
const ELF_PF_W: u32 = 2;
const ELF_PF_R: u32 = 4;

#[derive(Clone)]
struct ElfLoadSegment {
    offset: usize,
    vaddr: usize,
    filesz: usize,
    memsz: usize,
    align: usize,
    permission: MapPermission,
}

struct ParsedElf {
    is_shared_object: bool,
    entry: usize,
    phnum: usize,
    phent: usize,
    loads: Vec<ElfLoadSegment>,
    interp: Option<String>,
    phdr_vaddr: Option<usize>,
}

fn elf_u16(input: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([
        *input.get(offset)?,
        *input.get(offset + 1)?,
    ]))
}

fn elf_u32(input: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *input.get(offset)?,
        *input.get(offset + 1)?,
        *input.get(offset + 2)?,
        *input.get(offset + 3)?,
    ]))
}

fn elf_u64(input: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes([
        *input.get(offset)?,
        *input.get(offset + 1)?,
        *input.get(offset + 2)?,
        *input.get(offset + 3)?,
        *input.get(offset + 4)?,
        *input.get(offset + 5)?,
        *input.get(offset + 6)?,
        *input.get(offset + 7)?,
    ]))
}

fn read_file_exact(file: &(dyn File + Send + Sync), mut offset: usize, mut buf: &mut [u8]) -> bool {
    while !buf.is_empty() {
        let Ok(read) = file.read_kernel_at(offset, buf) else {
            return false;
        };
        if read == 0 || read > buf.len() {
            return false;
        }
        let Some(next_offset) = offset.checked_add(read) else {
            return false;
        };
        offset = next_offset;
        buf = &mut buf[read..];
    }
    true
}

fn elf_file_size(file: &(dyn File + Send + Sync)) -> Option<usize> {
    usize::try_from(file.get_stat().size).ok()
}

fn elf_load_align(raw_align: usize) -> Option<usize> {
    match raw_align {
        0 | 1 => Some(PAGE_SIZE),
        align if align.is_power_of_two() => Some(align.max(PAGE_SIZE)),
        _ => None,
    }
}

fn elf_align_up(value: usize, align: usize) -> Option<usize> {
    value
        .checked_add(align - 1)
        .map(|value| value & !(align - 1))
}

/// Parse only ELF64 metadata from a regular file.  Segment bytes remain in
/// the inode/page cache and are never copied into a temporary ELF buffer.
fn parse_elf64_file(file: &(dyn File + Send + Sync)) -> Option<ParsedElf> {
    let file_size = elf_file_size(file)?;
    if file_size < ELF64_EHDR_SIZE {
        return None;
    }

    let mut ehdr = [0u8; ELF64_EHDR_SIZE];
    if !read_file_exact(file, 0, &mut ehdr) {
        return None;
    }
    if ehdr[..4] != [0x7f, b'E', b'L', b'F']
        || ehdr[4] != 2
        || ehdr[5] != 1
        || ehdr[6] != 1
        || elf_u32(&ehdr, 20)? != 1
    {
        return None;
    }
    let machine = elf_u16(&ehdr, 18)?;
    #[cfg(target_arch = "riscv64")]
    if machine != 0x00f3 {
        return None;
    }
    #[cfg(target_arch = "loongarch64")]
    if machine != 0x0102 {
        return None;
    }

    let elf_type = elf_u16(&ehdr, 16)?;
    if elf_type != ELF_ET_EXEC && elf_type != ELF_ET_DYN {
        return None;
    }
    if elf_u16(&ehdr, 52)? as usize != ELF64_EHDR_SIZE {
        return None;
    }
    let phent = elf_u16(&ehdr, 54)? as usize;
    let phnum = elf_u16(&ehdr, 56)? as usize;
    if phent != ELF64_PHDR_SIZE || phnum == 0 || phnum > ELF_MAX_PROGRAM_HEADERS {
        return None;
    }
    let phoff = usize::try_from(elf_u64(&ehdr, 32)?).ok()?;
    let phdr_bytes = phnum.checked_mul(ELF64_PHDR_SIZE)?;
    let phend = phoff.checked_add(phdr_bytes)?;
    if phoff < ELF64_EHDR_SIZE || phoff % 8 != 0 || phend > file_size {
        return None;
    }

    let mut phdrs = vec![0u8; phdr_bytes];
    if !read_file_exact(file, phoff, &mut phdrs) {
        return None;
    }

    let mut loads = Vec::new();
    let mut interp = None;
    // Keep an explicitly declared PT_PHDR address until all PT_LOAD entries
    // have been parsed. The table's runtime address is only trustworthy when
    // its file bytes are covered by the same LOAD mapping.
    let mut declared_phdr_vaddr = None;
    for phdr in phdrs.chunks_exact(ELF64_PHDR_SIZE) {
        let typ = elf_u32(phdr, 0)?;
        let flags = elf_u32(phdr, 4)?;
        let offset = usize::try_from(elf_u64(phdr, 8)?).ok()?;
        let vaddr = usize::try_from(elf_u64(phdr, 16)?).ok()?;
        let filesz = usize::try_from(elf_u64(phdr, 32)?).ok()?;
        let memsz = usize::try_from(elf_u64(phdr, 40)?).ok()?;
        let align = usize::try_from(elf_u64(phdr, 48)?).ok()?;

        match typ {
            ELF_PT_LOAD => {
                // ELF requires p_vaddr and p_offset to have the same
                // congruence modulo p_align (when p_align is meaningful).
                // The loader additionally needs page congruence because its
                // file backing is indexed by 4 KiB page offsets.
                if align > 1 && vaddr % align != offset % align {
                    return None;
                }
                if filesz > memsz
                    || offset
                        .checked_add(filesz)
                        .map_or(true, |end| end > file_size)
                    || vaddr % PAGE_SIZE != offset % PAGE_SIZE
                    || elf_load_align(align).is_none()
                    || vaddr.checked_add(memsz).is_none()
                {
                    return None;
                }
                let mut permission = MapPermission::U;
                if flags & ELF_PF_R != 0 {
                    permission |= MapPermission::R;
                }
                if flags & ELF_PF_W != 0 {
                    permission |= MapPermission::W;
                }
                if flags & ELF_PF_X != 0 {
                    permission |= MapPermission::X;
                }
                loads.push(ElfLoadSegment {
                    offset,
                    vaddr,
                    filesz,
                    memsz,
                    align: elf_load_align(align)?,
                    permission,
                });
            }
            ELF_PT_INTERP => {
                if interp.is_some()
                    || filesz == 0
                    || filesz > memsz
                    || filesz > ELF_MAX_INTERP_PATH
                    || offset
                        .checked_add(filesz)
                        .map_or(true, |end| end > file_size)
                {
                    return None;
                }
                let mut path = vec![0u8; filesz];
                if !read_file_exact(file, offset, &mut path) {
                    return None;
                }
                let nul = path.iter().position(|byte| *byte == 0)?;
                if nul == 0 {
                    return None;
                }
                interp = Some(String::from(core::str::from_utf8(&path[..nul]).ok()?));
            }
            ELF_PT_PHDR => {
                let Some(file_end) = offset.checked_add(filesz) else {
                    return None;
                };
                if declared_phdr_vaddr.is_some()
                    || memsz < phdr_bytes
                    || offset > phoff
                    || phend > file_end
                    || file_end > file_size
                    || vaddr.checked_add(memsz).is_none()
                {
                    return None;
                }
                // p_vaddr names the beginning of the PT_PHDR segment. The
                // table itself may begin later if the segment covers a wider
                // file range.
                declared_phdr_vaddr = Some(vaddr.checked_add(phoff - offset)?);
            }
            _ => {}
        }
    }

    let entry = usize::try_from(elf_u64(&ehdr, 24)?).ok()?;
    if loads.is_empty()
        || !loads.iter().any(|segment| {
            segment.permission.contains(MapPermission::X)
                && segment.vaddr <= entry
                && segment
                    .vaddr
                    .checked_add(segment.memsz)
                    .is_some_and(|end| entry < end)
        })
    {
        return None;
    }

    let mut mapped_ranges: Vec<(usize, usize)> = loads
        .iter()
        .filter(|segment| segment.memsz != 0)
        .map(|segment| {
            let start = segment.vaddr & !(PAGE_SIZE - 1);
            let end = elf_align_up(segment.vaddr.checked_add(segment.memsz)?, PAGE_SIZE)?;
            Some((start, end))
        })
        .collect::<Option<Vec<_>>>()?;
    mapped_ranges.sort_unstable();
    if mapped_ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return None;
    }

    let file_mapped_phdr_vaddr = loads.iter().find_map(|segment| {
        let segment_file_end = segment.offset.checked_add(segment.filesz)?;
        if segment.offset <= phoff && phend <= segment_file_end {
            segment.vaddr.checked_add(phoff - segment.offset)
        } else {
            None
        }
    });
    // A PT_PHDR declaration must agree with the actual file-to-VA relation of
    // a PT_LOAD. Otherwise AT_PHDR could point into BSS (or an unrelated
    // page) even though the ELF metadata itself looks superficially valid.
    if let Some(declared) = declared_phdr_vaddr {
        if file_mapped_phdr_vaddr != Some(declared) {
            return None;
        }
    }
    let phdr_vaddr = declared_phdr_vaddr.or(file_mapped_phdr_vaddr);

    if let Some(phdr_addr) = phdr_vaddr {
        let phdr_end = phdr_addr.checked_add(phdr_bytes)?;
        if !loads.iter().any(|segment| {
            segment.vaddr <= phdr_addr
                && phdr_end <= segment.vaddr.checked_add(segment.memsz).unwrap_or(0)
                && segment.offset <= phoff
                && phend <= segment.offset.checked_add(segment.filesz).unwrap_or(0)
        }) {
            return None;
        }
    }

    Some(ParsedElf {
        is_shared_object: elf_type == ELF_ET_DYN,
        entry,
        phnum,
        phent,
        loads,
        interp,
        phdr_vaddr,
    })
}

impl MemorySet {
    /// Include sections in elf and trampoline and TrapContext and user stack,
    /// and return heap_bottom/user_sp/final_entry/main_entry metadata.
    /// Memoryset//堆底//用户栈顶//最终入口点（可能是解释器）//主程序入口点//程序头表地址//程序头表数量//程序头表项大小//解释器加载基址（如果有）
    pub fn from_elf(
        elf_data: &[u8],
    ) -> Option<(
        Self,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        Option<usize>,
    )> {
        Self::from_elf_with_interp_loader(elf_data, |_| None)
    }

    /// Build an ELF address space directly from regular files.  Only ELF
    /// metadata is read into kernel memory; PT_LOAD pages are faulted from the
    /// file page cache and private writable pages use COW.
    pub fn from_elf_file_with_interp_loader<F>(
        main_file: Arc<dyn File + Send + Sync>,
        mut load_interp: F,
    ) -> Option<(
        Self,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        Option<usize>,
    )>
    where
        F: FnMut(&str) -> Option<Arc<dyn File + Send + Sync>>,
    {
        let main_elf = parse_elf64_file(main_file.as_ref())?;
        let main_load_align = main_elf
            .loads
            .iter()
            .map(|segment| segment.align)
            .max()
            .unwrap_or(PAGE_SIZE);
        let main_load_bias = if main_elf.is_shared_object {
            elf_align_up(USER_APP_BASE, main_load_align)?
        } else {
            OFFSET_FOR_USER_APP
        };

        let memory_set = Self::new_bare();
        memory_set.map_user_trampoline();

        let mut max_end_vpn = VirtPageNum(0);
        let mut main_max_end_vpn = VirtPageNum(0);
        let phdr_addr = match main_elf.phdr_vaddr {
            Some(address) => address.checked_add(main_load_bias)?,
            None => 0,
        };
        let phnum = main_elf.phnum;
        let phent = main_elf.phent;
        let main_entry = main_elf.entry.checked_add(main_load_bias)?;
        if main_entry >= USER_TRAMPOLINE {
            return None;
        }
        let mut final_entry = main_entry;
        let mut interp_base = None;

        for segment in &main_elf.loads {
            let start = segment.vaddr.checked_add(main_load_bias)?;
            let area_end_vpn = memory_set.map_elf_file_segment(
                main_file.clone(),
                start,
                segment.offset,
                segment.filesz,
                segment.memsz,
                segment.permission,
            )?;
            max_end_vpn = max_end_vpn.max(area_end_vpn);
            main_max_end_vpn = main_max_end_vpn.max(area_end_vpn);
        }

        if let Some(interp_path) = main_elf.interp.as_deref() {
            let Some(interp_file) = load_interp(interp_path) else {
                // A PT_INTERP image cannot be started without its dynamic
                // linker. Falling back to the main entry would skip all
                // relocations and produce an apparently successful but
                // unusable execve.
                warn!(
                    "MemorySet::from_elf_file: PT_INTERP loader '{}' not found",
                    interp_path
                );
                return None;
            };
            let interp_elf = parse_elf64_file(interp_file.as_ref())?;
            // The interpreter is itself relocated at a runtime base. An
            // ET_EXEC interpreter requires a fixed layout and cannot be
            // treated as position-independent here.
            if !interp_elf.is_shared_object || interp_elf.interp.is_some() {
                warn!(
                    "MemorySet::from_elf_file: invalid PT_INTERP image '{}'",
                    interp_path
                );
                return None;
            }
            let interp_load_align = interp_elf
                .loads
                .iter()
                .map(|segment| segment.align)
                .max()
                .unwrap_or(PAGE_SIZE);
            const GUARD_PAGES: usize = 10;
            let interp_runtime_base = main_max_end_vpn
                .0
                .checked_mul(PAGE_SIZE)?
                .checked_add(GUARD_PAGES * PAGE_SIZE)?;
            memory_set
                .layout
                .write()
                .push_guard_area(main_max_end_vpn.0 * PAGE_SIZE, GUARD_PAGES);
            let interp_load_bias = elf_align_up(interp_runtime_base, interp_load_align)?;
            let candidate_entry = interp_elf.entry.checked_add(interp_load_bias)?;
            if candidate_entry >= USER_TRAMPOLINE {
                return None;
            }
            interp_base = Some(interp_load_bias);
            final_entry = candidate_entry;
            for segment in &interp_elf.loads {
                let start = segment.vaddr.checked_add(interp_load_bias)?;
                let area_end_vpn = memory_set.map_elf_file_segment(
                    interp_file.clone(),
                    start,
                    segment.offset,
                    segment.filesz,
                    segment.memsz,
                    segment.permission,
                )?;
                max_end_vpn = max_end_vpn.max(area_end_vpn);
            }
            info!(
                "MemorySet::from_elf_file: PT_INTERP loaded '{}', entry switched {:#x} -> {:#x}",
                interp_path, main_entry, final_entry
            );
        }

        // Main/interpreter segments -> guard -> stack -> guard -> heap.
        const GUARD_PAGES: usize = 10;
        let user_stack_bottom = max_end_vpn
            .0
            .checked_mul(PAGE_SIZE)?
            .checked_add(GUARD_PAGES * PAGE_SIZE)?;
        memory_set
            .layout
            .write()
            .push_guard_area(max_end_vpn.0 * PAGE_SIZE, GUARD_PAGES);
        let user_stack_top = user_stack_bottom.checked_add(USER_STACK_SIZE)?;
        if user_stack_top > USER_TRAMPOLINE {
            return None;
        }
        let stack_area = MapArea::new(
            user_stack_bottom.into(),
            user_stack_top.into(),
            MapType::Framed,
            MapPermission::R | MapPermission::W | MapPermission::U,
            PageSize::Page4K,
        );
        memory_set.layout.write().regions.insert(
            stack_area.vpn_range.get_start(),
            Arc::new(VersionedArea::new(stack_area)),
        );

        let heap_bottom = user_stack_top.checked_add(GUARD_PAGES * PAGE_SIZE)?;
        if heap_bottom >= USER_TRAMPOLINE {
            return None;
        }
        memory_set
            .layout
            .write()
            .push_guard_area(user_stack_top, GUARD_PAGES);
        let heap_bottom_vpn = VirtAddr::from(heap_bottom).std_ceil();
        memory_set.push(
            MapArea::new(
                heap_bottom_vpn.into(),
                heap_bottom_vpn.into(),
                MapType::Framed,
                MapPermission::R | MapPermission::W | MapPermission::U,
                PageSize::Page4K,
            ),
            None,
            heap_bottom,
        );
        memory_set.layout.write().init_heap(heap_bottom);

        #[cfg(target_arch = "riscv64")]
        memory_set.install_kernel_space();

        Some((
            memory_set,
            heap_bottom,
            user_stack_top,
            final_entry,
            main_entry,
            phdr_addr,
            phnum,
            phent,
            interp_base,
        ))
    }

    /// Insert the non-overlapping VMAs that implement a single PT_LOAD.
    /// Full file pages can be shared through the page cache.  The final
    /// partial page is private and explicitly zero-filled after p_filesz;
    /// subsequent BSS pages are lazy anonymous frames.
    fn map_elf_file_segment(
        &self,
        file: Arc<dyn File + Send + Sync>,
        start: usize,
        file_offset: usize,
        file_size: usize,
        mem_size: usize,
        permission: MapPermission,
    ) -> Option<VirtPageNum> {
        if file_size > mem_size || start % PAGE_SIZE != file_offset % PAGE_SIZE {
            return None;
        }
        if start >= USER_TRAMPOLINE || mem_size > USER_TRAMPOLINE - start {
            return None;
        }
        if mem_size == 0 {
            // There is no VMA to insert for a zero-sized PT_LOAD. Returning
            // zero keeps it out of the image end calculation.
            return Some(VirtPageNum(0));
        }

        let page_mask = PAGE_SIZE - 1;
        let map_start = start & !page_mask;
        let file_end = start.checked_add(file_size)?;
        let mem_end = start.checked_add(mem_size)?;
        let segment_end = elf_align_up(mem_end, PAGE_SIZE)?;
        if segment_end > USER_TRAMPOLINE {
            return None;
        }
        let base_file_page = file_offset / PAGE_SIZE;

        if file_size != 0 {
            let full_file_end = file_end & !page_mask;
            if map_start < full_file_end {
                self.insert_elf_file_area(
                    map_start,
                    full_file_end,
                    permission,
                    file.clone(),
                    base_file_page,
                    true,
                    None,
                )?;
            }
            if file_end & page_mask != 0 {
                let tail_start = full_file_end;
                let tail_file_page =
                    base_file_page.checked_add((tail_start - map_start) / PAGE_SIZE)?;
                self.insert_elf_file_area(
                    tail_start,
                    tail_start.checked_add(PAGE_SIZE)?,
                    permission,
                    file,
                    tail_file_page,
                    false,
                    Some(file_end),
                )?;
            }
        }

        let bss_start = if file_size == 0 {
            map_start
        } else {
            elf_align_up(file_end, PAGE_SIZE)?
        };
        if bss_start < segment_end {
            self.insert_elf_anonymous_area(bss_start, segment_end, permission)?;
        }
        Some(VirtAddr::from(mem_end).std_ceil())
    }

    fn insert_elf_file_area(
        &self,
        start: usize,
        end: usize,
        permission: MapPermission,
        file: Arc<dyn File + Send + Sync>,
        page_offset: usize,
        page_cache_cow: bool,
        file_zero_from: Option<usize>,
    ) -> Option<()> {
        if start >= end || start % PAGE_SIZE != 0 || end % PAGE_SIZE != 0 {
            return None;
        }
        let mut areas = self.layout.write();
        if areas.has_conflict(start, end - start) {
            warn!("MemorySet::from_elf_file: overlapping PT_LOAD VMA");
            return None;
        }
        let mut area = MapArea::new(
            start.into(),
            end.into(),
            MapType::File,
            permission,
            PageSize::Page4K,
        );
        area.backing_file = Some((file, page_offset));
        area.page_cache_cow = page_cache_cow;
        area.file_zero_from = file_zero_from;
        let key = area.vpn_range.get_start();
        areas
            .regions
            .insert(key, Arc::new(VersionedArea::new(area)));
        Some(())
    }

    fn insert_elf_anonymous_area(
        &self,
        start: usize,
        end: usize,
        permission: MapPermission,
    ) -> Option<()> {
        if start >= end || start % PAGE_SIZE != 0 || end % PAGE_SIZE != 0 {
            return None;
        }
        let mut areas = self.layout.write();
        if areas.has_conflict(start, end - start) {
            warn!("MemorySet::from_elf_file: overlapping PT_LOAD BSS VMA");
            return None;
        }
        let area = MapArea::new(
            start.into(),
            end.into(),
            MapType::Framed,
            permission,
            PageSize::Page4K,
        );
        let key = area.vpn_range.get_start();
        areas
            .regions
            .insert(key, Arc::new(VersionedArea::new(area)));
        Some(())
    }

    /// Build address space from a main ELF and an optional interpreter loader.
    fn from_elf_with_interp_loader<F>(
        elf_data: &[u8],
        mut load_interp: F,
    ) -> Option<(
        Self,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        Option<usize>,
    )>
    where
        F: FnMut(&str) -> Option<Vec<u8>>,
    {
        /// 获取对齐要求，返回至少为 PAGE_SIZE 的对齐值，或者 None 表示无效对齐
        fn load_align(raw_align: u64) -> Option<usize> {
            let align = usize::try_from(raw_align).ok()?;
            match align {
                0 | 1 => Some(PAGE_SIZE),
                _ if align.is_power_of_two() => Some(align.max(PAGE_SIZE)),
                _ => None,
            }
        }
        /// 把 value 向上对齐到 align 的倍数，返回 Some(对齐后的值) 或 None（溢出）
        fn align_up(value: usize, align: usize) -> Option<usize> {
            value
                .checked_add(align - 1)
                .map(|value| value & !(align - 1))
        }

        let memory_set = Self::new_bare();

        // 用户态信号处理后恢复跳板
        memory_set.map_user_trampoline();

        //读取elf头部，获取程序头表等信息
        let elf = xmas_elf::ElfFile::new(elf_data).unwrap();
        let elf_header = elf.header;

        //校验魔数是否相等
        let magic = elf_header.pt1.magic;
        if magic != [0x7f, 0x45, 0x4c, 0x46] {
            println!("invalid ELF magic: {:x?}", magic);
            return None;
        }

        //获取段数
        let ph_count = elf_header.pt2.ph_count();

        let mut max_end_vpn = VirtPageNum(0);
        let mut main_max_end_vpn = VirtPageNum(0);

        // The runtime load bias of ET_DYN images must preserve each PT_LOAD's
        // p_vaddr/p_offset alignment. Use the strongest requirement of the
        // image and reject malformed alignment values instead of mapping an
        // image with an invalid bias.
        let Some(main_load_align) = elf
            .program_iter()
            .try_fold(PAGE_SIZE, |max_align, segment| {
                if matches!(segment.get_type(), Ok(xmas_elf::program::Type::Load)) {
                    Some(max_align.max(load_align(segment.align())?))
                } else {
                    Some(max_align)
                }
            })
        else {
            warn!("MemorySet::from_elf: invalid main PT_LOAD alignment");
            return None;
        };
        let main_load_bias = match elf_header.pt2.type_().as_type() {
            xmas_elf::header::Type::SharedObject => align_up(USER_APP_BASE, main_load_align)?,
            _ => OFFSET_FOR_USER_APP,
        };

        let mut phdr_addr = 0;
        let phnum = ph_count as usize;
        let phent = elf_header.pt2.ph_entry_size() as usize;
        let mut final_entry =
            (elf.header.pt2.entry_point() as usize).checked_add(main_load_bias)?;
        let main_entry = final_entry;
        let mut saw_interp = false;
        let mut loaded_interp = false;
        let mut interp_path = None;

        let mut interp_base = None;

        //遍历程序头表，根据类型进行处理
        for i in 0..ph_count {
            //获取实例化的段
            let ph = elf.program_header(i).unwrap();
            match ph.get_type() {
                //如果是Load段
                Ok(xmas_elf::program::Type::Load) => {
                    let file_size = ph.file_size() as usize;
                    let mem_size = ph.mem_size() as usize;
                    let file_offset = ph.offset() as usize;
                    let virtual_addr = ph.virtual_addr() as usize;
                    if file_size > mem_size
                        || file_offset
                            .checked_add(file_size)
                            .map_or(true, |end| end > elf.input.len())
                        || load_align(ph.align()).is_none()
                    {
                        warn!("MemorySet::from_elf: invalid PT_LOAD segment");
                        return None;
                    }
                    //获取加载段的虚拟地址范围与权限
                    let start = virtual_addr.checked_add(main_load_bias)?;
                    let end = start.checked_add(mem_size)?;
                    let start_va: VirtAddr = start.into();
                    let end_va: VirtAddr = end.into();
                    let mut map_perm = MapPermission::U;
                    let ph_flags = ph.flags();
                    if ph_flags.is_read() {
                        map_perm |= MapPermission::R;
                    }
                    if ph_flags.is_write() {
                        map_perm |= MapPermission::W;
                    }
                    if ph_flags.is_execute() {
                        map_perm |= MapPermission::X;
                    }

                    //新建逻辑段实例并更新结尾的最大虚拟页号
                    let map_area = MapArea::new(
                        start_va,
                        end_va,
                        MapType::Framed,
                        map_perm,
                        PageSize::Page4K,
                    );
                    let area_end_vpn = map_area.vpn_range.get_end();
                    if area_end_vpn > max_end_vpn {
                        max_end_vpn = area_end_vpn;
                    }
                    if area_end_vpn > main_max_end_vpn {
                        main_max_end_vpn = area_end_vpn;
                    }
                    //将文件数据复制到逻辑段中
                    memory_set.push(
                        map_area,
                        Some(&elf.input[file_offset..file_offset + file_size]),
                        start,
                    );
                    if ph.offset() <= elf_header.pt2.ph_offset()
                        && elf_header.pt2.ph_offset() < ph.offset() + ph.file_size()
                    {
                        phdr_addr = (ph.virtual_addr() + (elf_header.pt2.ph_offset() - ph.offset()))
                            as usize
                            + main_load_bias;
                    }
                }
                Ok(xmas_elf::program::Type::Interp) => {
                    saw_interp = true;
                    let offset = ph.offset() as usize;
                    let size = ph.file_size() as usize;
                    interp_path = Some(String::from(
                        core::str::from_utf8(&elf.input[offset..offset + size])
                            .unwrap_or("")
                            .trim_end_matches('\0'),
                    ));
                }
                // PHDR 可用于更稳定地提供 AT_PHDR。
                Ok(xmas_elf::program::Type::Phdr) => {
                    if phdr_addr == 0 {
                        phdr_addr = ph.virtual_addr() as usize + main_load_bias;
                    }
                }
                // 这些段通常由 LOAD 段覆盖或仅提供元信息，不需要单独映射。
                Ok(_other) => {
                    trace!("ignoring ELF program header of type {:?}", _other);
                    // ignored intentionally
                }
                // 架构私有段（例如 RISCV_ATTRIBUTES）会走这里，安全忽略即可。
                Err(_raw_type) => {
                    trace!("ignoring ELF program header of unknown type");
                    // ignored intentionally
                }
            }
        }
        if let Some(interp_path) = interp_path.as_deref() {
            if let Some(interp_data) = load_interp(interp_path) {
                let interp_elf = xmas_elf::ElfFile::new(interp_data.as_slice()).unwrap();
                const GUARD_PAGES: usize = 10;
                let interp_runtime_base = main_max_end_vpn.0 * PAGE_SIZE + GUARD_PAGES * PAGE_SIZE;
                memory_set
                    .layout
                    .write()
                    .push_guard_area(main_max_end_vpn.0 * PAGE_SIZE, GUARD_PAGES);
                let Some(interp_load_align) =
                    interp_elf
                        .program_iter()
                        .try_fold(PAGE_SIZE, |max_align, segment| {
                            if matches!(segment.get_type(), Ok(xmas_elf::program::Type::Load)) {
                                Some(max_align.max(load_align(segment.align())?))
                            } else {
                                Some(max_align)
                            }
                        })
                else {
                    warn!("MemorySet::from_elf: invalid interpreter PT_LOAD alignment");
                    return None;
                };
                let interp_load_bias = align_up(interp_runtime_base, interp_load_align)?;
                interp_base = Some(interp_load_bias);
                final_entry =
                    interp_load_bias.checked_add(interp_elf.header.pt2.entry_point() as usize)?;
                loaded_interp = true;
                info!(
                    "MemorySet::from_elf: PT_INTERP loaded '{}', entry switched {:#x} -> {:#x}",
                    interp_path, main_entry, final_entry
                );
                for interp_ph in interp_elf.program_iter() {
                    if let Ok(xmas_elf::program::Type::Load) = interp_ph.get_type() {
                        let file_size = interp_ph.file_size() as usize;
                        let mem_size = interp_ph.mem_size() as usize;
                        let file_offset = interp_ph.offset() as usize;
                        let virtual_addr = interp_ph.virtual_addr() as usize;
                        if file_size > mem_size
                            || file_offset
                                .checked_add(file_size)
                                .map_or(true, |end| end > interp_data.len())
                            || load_align(interp_ph.align()).is_none()
                        {
                            warn!("MemorySet::from_elf: invalid interpreter PT_LOAD segment");
                            return None;
                        }
                        let start_va = interp_load_bias.checked_add(virtual_addr)?;
                        let end_va = start_va.checked_add(mem_size)?;
                        let mut map_perm = MapPermission::U;
                        let interp_flags = interp_ph.flags();
                        if interp_flags.is_read() {
                            map_perm |= MapPermission::R;
                        }
                        if interp_flags.is_write() {
                            map_perm |= MapPermission::W;
                        }
                        if interp_flags.is_execute() {
                            map_perm |= MapPermission::X;
                        }
                        let data = &interp_data[file_offset..file_offset + file_size];
                        let interp_end_vpn: VirtPageNum = VirtAddr::from(end_va).std_ceil();
                        if interp_end_vpn > max_end_vpn {
                            max_end_vpn = interp_end_vpn;
                        }
                        memory_set.push(
                            MapArea::new(
                                start_va.into(),
                                end_va.into(),
                                MapType::Framed,
                                map_perm,
                                PageSize::Page4K,
                            ),
                            Some(data),
                            start_va,
                        );
                    }
                }
            } else {
                warn!(
                    "MemorySet::from_elf: PT_INTERP present but loader '{}' not found; fallback to main entry",
                    interp_path
                );
            }
        }
        if saw_interp && !loaded_interp {
            info!(
                "MemorySet::from_elf: PT_INTERP present but unresolved, using main entry 0x{:x}",
                final_entry
            );
        }
        if !saw_interp {
            info!(
                "MemorySet::from_elf: no PT_INTERP, using main entry 0x{:x}",
                final_entry
            );
        }
        debug!("MemorySet::from_elf: mapped common areas");
        // 按顺序布局：主程序/解释器段 -> guard -> 用户栈 -> guard -> 堆。
        const GUARD_PAGES: usize = 10;
        let user_stack_bottom = max_end_vpn
            .0
            .checked_mul(PAGE_SIZE)?
            .checked_add(GUARD_PAGES * PAGE_SIZE)?;
        memory_set
            .layout
            .write()
            .push_guard_area(max_end_vpn.0 * PAGE_SIZE, GUARD_PAGES);
        let user_stack_top = user_stack_bottom.checked_add(USER_STACK_SIZE)?;
        if user_stack_top > USER_TRAMPOLINE {
            return None;
        }
        let stack_area = MapArea::new(
            user_stack_bottom.into(),
            user_stack_top.into(),
            MapType::Framed,
            MapPermission::R | MapPermission::W | MapPermission::U,
            PageSize::Page4K,
        );
        memory_set.layout.write().regions.insert(
            stack_area.vpn_range.get_start(),
            Arc::new(VersionedArea::new(stack_area)),
        );
        let heap_bottom = user_stack_top.checked_add(GUARD_PAGES * PAGE_SIZE)?;
        if heap_bottom >= USER_TRAMPOLINE {
            return None;
        }
        memory_set
            .layout
            .write()
            .push_guard_area(user_stack_top, GUARD_PAGES);
        let heap_bottom_vpn = VirtAddr::from(heap_bottom).std_ceil();
        memory_set.push(
            MapArea::new(
                heap_bottom_vpn.into(),
                heap_bottom_vpn.into(),
                MapType::Framed,
                MapPermission::R | MapPermission::W | MapPermission::U,
                PageSize::Page4K,
            ),
            None,
            heap_bottom,
        );
        // 初始化堆起点与 program break（brk 从堆底开始，可随后用 brk/sbrk 增长）
        memory_set.layout.write().init_heap(heap_bottom);
        // map TrapContext
        // la64下不需要映射
        // 对于riscv，需要在创建进程时再映射
        /*
        #[cfg(target_arch = "riscv64")]
        debug!("MemorySet::from_elf: mapping TrapContext");
        #[cfg(target_arch = "riscv64")]
        memory_set.push(
            MapArea::new(
                TRAP_CONTEXT_BASE.into(),
                TRAMPOLINE.into(),
                MapType::Framed,
                MapPermission::R | MapPermission::W,
            ),
            None,
            TRAP_CONTEXT_BASE,
        ); */
        #[cfg(target_arch = "riscv64")]
        memory_set.install_kernel_space();

        debug!("MemorySet::from_elf: mapped all areas");
        Some((
            memory_set,
            heap_bottom,
            user_stack_top,
            final_entry,
            main_entry,
            phdr_addr,
            phnum,
            phent,
            interp_base,
        ))
    }
}
