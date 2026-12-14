//! Kernel mappings and trampoline installation.

use super::*;

impl MemorySet {
    /// 将内核根页表的高半地址空间引用进页表
    ///
    /// 从第一次调用此函数开始，内核的根页表按约定不再变化
    /// 直接复制根页表的高半部分
    #[cfg(target_arch = "riscv64")]
    pub(super) fn install_kernel_space(&self) {
        let kernel_space = &KERNEL_SPACE;
        let kernel_pt = kernel_space.page_table.read();
        self.page_table.write().share_kernel_half(&kernel_pt);
    }

    /// Mention that trampoline is not collected by areas.
    #[allow(unused)]
    #[cfg(target_arch = "riscv64")]
    fn map_trampoline(&self) {
        info!("mapping trampoline");
        self.page_table.write().map(
            VirtAddr::from(TRAMPOLINE).into(),
            PhysAddr::from(strampoline as *const () as usize & !crate::CACHED_KERNEL_BASE).into(),
            PTEFlags::R | PTEFlags::X,
            PageSize::Page4K, // 默认标准页大小
        );
    }

    // 用户态使用的跳板页（主要用于信号处理后恢复）
    pub(super) fn map_user_trampoline(&self) {
        info!("mapping user trampoline");
        self.page_table.write().map(
            VirtAddr::from(USER_TRAMPOLINE).into(),
            PhysAddr::from(strampoline as *const () as usize & !crate::CACHED_KERNEL_BASE).into(),
            PTEFlags::R | PTEFlags::X | PTEFlags::U,
            PageSize::Page4K, // 默认标准页大小
        );
    }
    /// 创建并映射内核空间
    ///
    /// 不含页帧，仅映射到页表(rv)，初始化时映射，后续不再修改。
    /// 主要针对 riscv，la 下内核使用 MMU 的映射窗口，
    /// 所以对于 la 这部分无意义，只 push 段。
    pub(super) fn new_kernel() -> Self {
        let memory_set = Self::new_bare();

        info!(
            ".text [{:#x}, {:#x})",
            stext as *const () as usize, etext as *const () as usize
        );
        info!(
            ".rodata [{:#x}, {:#x})",
            srodata as *const () as usize, erodata as *const () as usize
        );
        info!(
            ".data [{:#x}, {:#x})",
            sdata as *const () as usize, edata as *const () as usize
        );
        info!(
            ".bss [0x{:x}, 0x{:x})",
            sbss_with_stack as *const () as usize, ebss as *const () as usize
        );

        #[cfg(target_arch = "riscv64")]
        {
            memory_set.map_trampoline();
            memory_set.map_user_trampoline();
        }

        info!("mapping .text section");
        memory_set.push(
            MapArea::new(
                (stext as *const () as usize).into(),
                (etext as *const () as usize).into(),
                MapType::Windowed,
                MapPermission::R | MapPermission::X,
                PageSize::Page2M,
            ),
            None,
            stext as *const () as usize,
        );

        info!("mapping .rodata section");
        memory_set.push(
            MapArea::new(
                (srodata as *const () as usize).into(),
                (erodata as *const () as usize).into(),
                MapType::Windowed,
                MapPermission::R,
                PageSize::Page2M,
            ),
            None,
            srodata as *const () as usize,
        );

        info!("mapping .data section");
        memory_set.push(
            MapArea::new(
                (sdata as *const () as usize).into(),
                (edata as *const () as usize).into(),
                MapType::Windowed,
                MapPermission::R | MapPermission::W,
                PageSize::Page2M,
            ),
            None,
            sdata as *const () as usize,
        );

        info!("mapping .bss section");
        memory_set.push(
            MapArea::new(
                (sbss_with_stack as *const () as usize).into(),
                (ebss as *const () as usize).into(),
                MapType::Windowed,
                MapPermission::R | MapPermission::W,
                PageSize::Page2M,
            ),
            None,
            sbss_with_stack as *const () as usize,
        );

        #[cfg(target_arch = "loongarch64")]
        {
            info!("mapping memory for devices");

            let memory = boot_memory();
            // DMA 区间在布局中保存为物理地址，加入内核空间前抬入缓存窗口。
            let dma_start = memory.dma_start | CACHED_KERNEL_BASE;
            let dma_end = memory.dma_end | CACHED_KERNEL_BASE;

            memory_set.push(
                MapArea::new(
                    dma_start.into(),
                    dma_end.into(),
                    MapType::Identical,
                    MapPermission::R | MapPermission::W,
                    PageSize::Page4K,
                ),
                None,
                dma_start,
            );

            info!("mapping physical memory");

            memory_set.push(
                MapArea::new(
                    LOWRAM_BASE.into(),
                    LOWRAM_END.into(),
                    MapType::Identical,
                    MapPermission::R | MapPermission::W,
                    PageSize::Page4K,
                ),
                None,
                LOWRAM_BASE,
            );
        }

        #[cfg(target_arch = "riscv64")]
        {
            info!("mapping physical memory");

            // Windowed VA = CACHED_KERNEL_BASE + PA。映射上界来自启动内存布局
            //（virt 上由 DTB 决定），不再使用编译期常量。
            let start = ekernel as *const () as usize;
            let end = boot_memory().memory_end | CACHED_KERNEL_BASE;

            memory_set.push(
                MapArea::new(
                    start.into(),
                    end.into(),
                    MapType::Windowed,
                    MapPermission::R | MapPermission::W,
                    PageSize::Page2M,
                ),
                None,
                start,
            );
        }

        info!("mapping memory-mapped registers");
        for &(base, size) in MMIO {
            // MMIO 物理地址抬进窗口（设备访问按 UNCACHED 窗口约定，
            // rv 下与 CACHED_KERNEL_BASE 同值）；保持 4K 页以免 2M 页对齐问题。
            memory_set.push(
                MapArea::new(
                    (base | UNCACHED_KERNEL_BASE).into(),
                    ((base + size) | UNCACHED_KERNEL_BASE).into(),
                    MapType::Windowed,
                    MapPermission::R | MapPermission::W,
                    PageSize::Page4K,
                ),
                None,
                base,
            );
        }

        memory_set
    }
}
