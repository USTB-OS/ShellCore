//! 先选出主核初始化共享资源，再由各核独立进入调度器。
use crate::{arch, drivers, fs, logging, mm, process};
use core::sync::atomic::{AtomicBool, Ordering};

// 主核要清空 BSS，选举标记必须位于数据段。
#[link_section = ".data"]
static PRIMARY_CLAIMED: AtomicBool = AtomicBool::new(false);

/// clear BSS segment
fn clear_bss() {
    extern "C" {
        fn sbss();
        fn ebss();
    }
    unsafe {
        core::slice::from_raw_parts_mut(
            sbss as *const () as usize as *mut u8,
            ebss as *const () as usize - sbss as *const () as usize,
        )
        .fill(0);
    }
}

pub(super) fn start(hart_id: usize, boot_info: usize) -> ! {
    let primary = PRIMARY_CLAIMED
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok();
    #[cfg(target_arch = "loongarch64")]
    arch::la::mm::la_kernel_init_mem();

    if primary {
        clear_bss();
        logging::init();
        mm::init(boot_info);
        #[cfg(initproc = "mmtest")]
        drivers::block::cache::regression();
    } else {
        #[cfg(target_arch = "riscv64")]
        mm::switch_mm(mm::kernel_token());
    }

    arch::trap::init();
    if primary {
        init_devices();
        fs::set_up_env_final();
        fs::mount_procfs();
        fs::list_apps();
        process::init::start_tasks();
    }
    arch::trap::enable_timer_interrupt();
    arch::timer::set_next_trigger(process::scheduler::runqueue::SCHED_OTHER);
    #[cfg(board = "virt")]
    if primary {
        arch::hart::start_secondary_harts(hart_id);
    }
    process::run_tasks()
}

fn init_devices() {
    #[cfg(target_arch = "loongarch64")]
    drivers::search_pci();
    #[cfg(board = "2k1000")]
    drivers::board::la2k1000::print_ahci_info();
    lazy_static::initialize(&drivers::net::NET_DEVICE);
    lazy_static::initialize(&crate::net::NET_IFACE);
}
