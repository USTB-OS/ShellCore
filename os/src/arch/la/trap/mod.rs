// 正在为la64重写
// 参考https://godones.github.io/rCoreloongArch/app.html
use crate::process::scheduler::processor::current_user_asid;
mod context;
mod ale;
use ale::handle_ale;

use crate::{KERNEL_STACK_SIZE, PAGE_SIZE, get_hart_id};
use crate::mm::{read_user, write_user, MemorySet, FaultAccess};
use crate::syscall::syscall;
use crate::task::{
    KernelStack, SignalFlags,
    current_add_signal, current_task, current_tid, current_trap_cx,
    current_user_mm, current_user_token, exit_current_and_run_next,
    suspend_current_and_run_next,
};
use alloc::sync::Arc;
use core::arch::{asm, global_asm};
global_asm!(include_str!("trap.S"));

extern "C" {
    fn __alltraps();
    fn __k_alltraps();
}

use core::sync::atomic::{AtomicUsize, Ordering};

static UBOOT_TRAP_HANDLER: AtomicUsize = AtomicUsize::new(0);

/// 诊断：k_trap_handler 被调用的次数
pub static K_TRAP_COUNT: AtomicUsize = AtomicUsize::new(0);

pub fn get_uboot_trap_handler_from_csr() {
    let eentry: usize;
    unsafe { asm!("csrrd {}, 0xc", out(reg) eentry); }
    UBOOT_TRAP_HANDLER.store(eentry, Ordering::SeqCst);
}

pub fn set_uboot_trap_handler_to_csr() {
    let eentry = UBOOT_TRAP_HANDLER.load(Ordering::SeqCst);
    if eentry == 0 { return; }
    unsafe { asm!("csrwr {}, 0xc", inout(reg) eentry => _); }
}

/// 内核态trap处理入口，由 __k_alltraps 调用
/// trap_cx 指向栈上保存的 TrapContext
/// 目前主要用于处理未对齐访存异常（ALE）
#[no_mangle]
pub extern "C" fn k_trap_handler(trap_cx: *mut TrapContext) {
    // 诊断用，递增调用计数
    K_TRAP_COUNT.fetch_add(1, Ordering::SeqCst);
    trace!("[kernel] k_trap_handler called, count={:#x}", K_TRAP_COUNT.load(Ordering::SeqCst));

    // 防止嵌套 trap 循环
    set_uboot_trap_handler_to_csr();

    let cx = unsafe { &mut *trap_cx };

    let estat: usize;
    let badv: usize;
    unsafe {
        asm!("csrrd {}, 0x5", out(reg) estat);
        asm!("csrrd {}, 0x7", out(reg) badv);
    }

    let ecode = (estat >> 16) & 0x3f;

    match ecode {
        0x9 => handle_ale(cx, badv, false).unwrap_or_else(|reason| {
            panic!("[kernel] ALE emulation failed: reason={}, era=0x{:x}, badv=0x{:x}",
                reason, cx.get_rt(), badv);
        }),
        _ => {
            panic!("[kernel] unhandled kernel trap: ecode=0x{:x}, era=0x{:x}, badv=0x{:x}",
                ecode, cx.get_rt(), badv);
        }
    }

    // 恢复内核 trap 入口
    set_kernel_trap_entry();

    // 这里会自动返回到 __k_restore
}

#[no_mangle]
/// handle trap from kernel
/// Unimplement: traps/interrupts/exceptions from kernel mode
/// Todo: Chapter 9: I/O device
/// 在我们现在的实现中，io设备不需要使用这个函数，先不删除
/// 改为调试信息打印
pub fn trap_from_kernel() -> ! {
    let estat: usize;
    let era: usize;
    let badv: usize;
    let badi: usize;
    unsafe {
        asm!("csrrd {estat}, 0x5", estat = out(reg) estat);
        asm!("csrrd {era}, 0x6", era = out(reg) era);
        asm!("csrrd {badv}, 0x7", badv = out(reg) badv);
        asm!("csrrd {badi}, 0x8", badi = out(reg) badi);
    }
    let hart_id = get_hart_id();
    let (ecode_name, ecode, esubcode, timer_pending) = decode_estat(estat);
    error!(
        "[kernel][panic] trap_from_kernel: hart={}, ESTAT=0x{:x}, ECODE={}(0x{:x}), ESUBCODE=0x{:x}, timer_pending={}, ERA=0x{:x}, BADV=0x{:x}, BADI=0x{:x}",
        hart_id,
        estat,
        ecode_name,
        ecode,
        esubcode,
        timer_pending,
        era,
        badv,
        badi
    );
    if let Some(task) = current_task() {
        let mm = task.mm();
        let Some(mm) = mm else {
            error!("[kernel][panic] current task has no user mm");
            loop {}
        };
        error!("[kernel][panic] pid={}, tid={}", task.getpid(), task.gettid());
        mm.debug_dump_areas(Some(badv), Some(era));
    } else {
        error!("[kernel][panic] no current task on this hart");
    }
    debug!(
        "a trap from kernel! hart={}, estat=0x{:x}, ecode={}(0x{:x}), esubcode=0x{:x}, timer_pending={}, era=0x{:x}, badv=0x{:x}, badi=0x{:x}",
        hart_id,
        estat,
        ecode_name,
        ecode,
        esubcode,
        timer_pending,
        era,
        badv,
        badi
    );
    loop{}
}

/// Initialize trap handling
pub fn init() {
    get_uboot_trap_handler_from_csr();
    let target = __k_alltraps as *const () as usize;
    // 诊断：打印 __k_alltraps 地址和 U-Boot EENTRY 值
    let uboot_eentry = UBOOT_TRAP_HANDLER.load(Ordering::SeqCst);
    println!("[kernel] trap::init: uboot_eentry=0x{:x}, __k_alltraps=0x{:x}", uboot_eentry, target);
    set_kernel_trap_entry();
    crate::arch::la::ipi::init_runtime_ipi();
    // 回读确认
    let verify: usize;
    unsafe { asm!("csrrd {}, 0xc", out(reg) verify); }
    println!("[kernel] trap::init: EENTRY after set=0x{:x}", verify);
}

// 从内核trap时的入口
fn set_kernel_trap_entry() {
    let target = __k_alltraps as *const () as usize;
    unsafe {
        asm!(
            "csrwr {},0xc",
            inout(reg) target => _,
        );
    }
}

/// enable timer interrupt in supervisor mode
/// 可能有问题，后续修复
pub fn enable_timer_interrupt() {
    crate::arch::timer::init_board_freq();
    unsafe {
        asm!("csrwr {}, 0x44", inout(reg) 1 => _);// 清除定时器中断
        let mut ecfg: usize;
        asm!("csrrd {}, 0x4", out(reg) ecfg);
        asm!("csrwr {}, 0x4", inout(reg) ecfg | (1 << 11) => _); // 使能定时器中断
        // 与riscv侧思路一致：这里只打开中断源，不在内核态全局开中断位。
        // 内核态保持IE关闭，可避免空闲内核代码被时钟中断打入trap_from_kernel。
    }
}


#[derive(Debug)]
enum Cause {
    Syscall,
    TimeInterrupt,
    Ipi,
    Other,
}

const BRK_PROCESS_NAME: &str = "brk";
const BRK_PRINTF_START: usize = 0x13e8;
const BRK_PRINTF_END: usize = 0x16bc;
const SYS_WRITE: usize = 64;
const SYS_BRK: usize = 214;

fn decode_estat(estat: usize) -> (&'static str, usize, usize, bool) {
    let ecode = (estat >> 16) & 0x3f;
    let esubcode = (estat >> 22) & 0x1ff;
    let timer_pending = ((estat >> 11) & 1) != 0;

    let name = match ecode {
        0 => "INT",
        1 => "PIL",
        2 => "PIS",
        3 => "PIF",
        4 => "PME",
        5 => "PNR",
        6 => "PNX",
        7 => "PPI",
        8 => match esubcode {
            0 => "ADEF",
            1 => "ADEM",
            _ => "ADE",
        },
        9 => "ALE",
        10 => "BCE",
        11 => "SYS",
        12 => "BRK",
        13 => "INE",
        14 => "IPE",
        15 => "FPD",
        16 => "SXD",
        17 => "ASXD",
        18 => match esubcode {
            0 => "FPE",
            1 => "VFPE",
            _ => "FPE?",
        },
        19 => match esubcode {
            0 => "WPEF",
            1 => "WPEM",
            _ => "WATCH",
        },
        20 => "BTDIS",
        21 => "BTE",
        22 => "GSPR",
        23 => "HVC",
        24 => match esubcode {
            0 => "GCSC",
            1 => "GCHC",
            _ => "GCM",
        },
        25 => "SE",
        _ => "UNKNOWN",
    };

    (name, ecode, esubcode, timer_pending)
}

fn is_brk_process() -> bool {
    current_task()
        .map(|task| {
            let comm = task.name();
            let len = comm.iter().position(|byte| *byte == 0).unwrap_or(comm.len());
            core::str::from_utf8(&comm[..len])
                .map(|name| name == BRK_PROCESS_NAME || name.ends_with("/brk"))
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

fn debug_dump_user_stack_window(tag: &str, mm: &MemorySet, sp: usize, words: usize) {
    error!(
        "[kernel] brk_stack {}: sp=0x{:x}, dumping {} words",
        tag,
        sp,
        words
    );
    for index in 0..words {
        let va = sp + index * core::mem::size_of::<usize>();
        match read_user(mm, va as *const usize) {
            Ok(value) => {
                error!(
                    "[kernel] brk_stack {}: [0x{:x}] = 0x{:x}",
                    tag,
                    va,
                    value
                );
            }
            Err(_) => {
                error!(
                    "[kernel] brk_stack {}: [0x{:x}] = <unmapped>",
                    tag,
                    va
                );
            }
        }
    }
}

fn debug_dump_brk_snapshot(tag: &str, cx: &TrapContext, mm: &MemorySet) {
    error!(
        "[kernel] brk_trace {}: era=0x{:x}, user_sp=0x{:x}, a0=0x{:x}, a1=0x{:x}, a2=0x{:x}, a3=0x{:x}, a4=0x{:x}, a5=0x{:x}, a6=0x{:x}, a7=0x{:x}",
        tag,
        cx.get_rt(),
        cx.r[3],
        cx.r[4],
        cx.r[5],
        cx.r[6],
        cx.r[7],
        cx.r[8],
        cx.r[9],
        cx.r[10],
        cx.r[11],
    );
    debug_dump_user_stack_window(tag, mm, cx.r[3], 24);
}

/// trap handler
/// 从riscv的trap handler改写
/// 参考https://www.loongson.cn/uploads/images/2023041918133323805.%E9%BE%99%E8%8A%AF%E6%9E%B6%E6%9E%84%E5%8F%82%E8%80%83%E6%89%8B%E5%86%8C%E5%8D%B7%E4%B8%80_r1p03.pdf
/// 的111页和97页
#[no_mangle]
pub fn trap_handler() -> ! {
    //println!("[kernel] trap_handler called CPU ID: {}", get_hart_id());
    // 设置内核态异常入口，防止嵌套中断时重入 __alltraps 破坏上下文
    set_kernel_trap_entry();
    trace!("[kernel] called trap_handler");
    let estat :usize;
    let era :usize;
    let badv :usize;
    let badi :usize;


    unsafe {
        asm!("csrrd {}, 0x5", out(reg) estat);
        asm!("csrrd {}, 0x6", out(reg) era);
        asm!("csrrd {}, 0x7", out(reg) badv);
        asm!("csrrd {}, 0x8", out(reg) badi);
    };
    // Clear the delivered action before publishing its sequence ack. A later
    // shootdown may reuse the same level-triggered action bit immediately after
    // the ack and must not be consumed by this trap instance.
    let ipi_pending = estat & crate::arch::la::ipi::IPI_INTERRUPT_BIT != 0;
    if ipi_pending {
        crate::arch::la::ipi::take_ipi_actions();
    }
    // Must precede every lock that a page-table modifier may hold. This closes
    // the user/kernel transition race with synchronous TLB shootdowns.
    crate::mm::leave_user_mm();
    // 具体需要查表，位于手册111页表格
    //11_0000_0000_0000_0000=>页表
    //3_0000_0000_0000_0000=>取指操作页无效例外
    
    // Vol. 1 defines the architectural IPI line as ESTAT.IS[12]. Its IOCSR
    // status may contain actions unrelated to a TLB shootdown, so acknowledge
    // the complete snapshot. `leave_user_mm` above has already completed a
    // matching shootdown before this handler takes any page-table lock.
    let cause = if ipi_pending {
        Cause::Ipi
    } else if ((estat >> 11) & 1)  != 0 {
        Cause::TimeInterrupt
    } else if ((estat >> 16) & 0x3fff) == 0xb {
        Cause::Syscall
    } else {
        Cause::Other
    };
    let (ecode_name, ecode, esubcode, _) = decode_estat(estat);
        // 目前实现还不完善
    match cause {
        Cause::Syscall => {
            let mut cx = current_trap_cx();
            let syscall_id = cx.r[11];
            trace!("[kernel] trap_handler: syscall_id={}, pid={}, tid={}, hart_id={}, era=0x{:x} , ra=0x{:x}, sp=0x{:x}", syscall_id, current_task().unwrap().getpid(), current_tid(), get_hart_id(), cx.get_rt(), cx.r[1], cx.r[2]);
            let should_trace = is_brk_process() && matches!(syscall_id, SYS_WRITE | SYS_BRK);
            if should_trace {
                 //debug_dump_brk_snapshot("before_syscall", cx, current_user_token());
            }
            cx.set_rt(cx.get_rt() + 4);
            // get system call return value
            let result = syscall(
                syscall_id,
                [cx.r[4], cx.r[5], cx.r[6], cx.r[7], cx.r[8], cx.r[9]]
            );
            // cx is changed during sys_exec, so we have to call it again
            cx = current_trap_cx();
            if result == crate::syscall::errno::Errno::ERESTART.as_isize() {
                cx.set_rt(cx.get_rt() - 4);
            } else {
                cx.r[4] = result as usize;
            }
            if should_trace {
                //debug_dump_brk_snapshot("after_syscall", cx, current_user_token());
            }
        }
        Cause::TimeInterrupt => {
            unsafe {
                asm!("csrwr {}, 0x44", inout(reg) 1 => _);// 清除定时器中断
            }
            suspend_current_and_run_next();
        }
        // The LoongArch kernel disables CRMD.IE. An IPI does not preempt an
        // arbitrary kernel section, and `idle 0` consumes the pending action
        // after it returns to this scheduler loop. Keep the established TLB
        // shootdown protocol untouched here.
        Cause::Ipi => {}
        Cause::Other => {
            if ecode == 0x9 {
                let cx = current_trap_cx();
                match handle_ale(cx, badv, true) {
                    Ok(()) => {
                        trap_return();
                    }
                    Err(reason) => {
                        debug!(
                            "[trap] user ALE emulation failed: reason={}, hart_id={}, estat=0x{:x}, era=0x{:x}, badv=0x{:x}, badi=0x{:x}",
                            reason,
                            get_hart_id(),
                            estat,
                            era,
                            badv,
                            badi
                        );
                    }
                }
            }
            debug!("[trap] other trap: hart[{}], tid[{}], estat=0x{:x}, ecode={}(0x{:x}), esubcode=0x{:x}, era=0x{:x}, badv=0x{:x}, badi=0x{:x}",
                get_hart_id(),
                current_tid(),
                estat,
                ecode_name,
                ecode,
                esubcode,
                era,
                badv,
                badi
            );
            let access = match ecode {
                1 | 5 => Some(FaultAccess::Read),
                2 => Some(FaultAccess::Write),
                3 | 6 => Some(FaultAccess::Execute),
                4 => Some(FaultAccess::Modified),
                _ => None,
            };
            if let Some(access) = access {
                crate::process::user_trap::page_fault(badv, access, era);
            } else {
                current_add_signal(SignalFlags::SIGSEGV);
            }
        }
    }
    trap_return();
}


#[no_mangle]
/// return to user space
/// 参考riscv的实现，修改内存相关
pub fn trap_return() -> ! {
    trace!("[kernel] trap_return: returning to user space");
    crate::process::user_trap::prepare_return();

    // 直接用物理地址
    let trap_cx_ptr = current_trap_cx() as *mut TrapContext;
    let user_satp = current_user_token();
    let id = current_user_asid();
    //println!("[kernel] trap_return: user_satp=0x{:x}, id=0x{:x}, trap_cx_ptr=0x{:x}", user_satp, id, trap_cx_ptr as usize);
    unsafe {
        let mut euen: usize;
        asm!("csrrd {}, 0x2", out(reg) euen);
        // FPE (bit 0) and SXE/LSX (bit 1) must be enabled before returning
        // to glibc: its dynamic loader uses LSX vector loads during startup.
        euen |= 0x3;
        asm!("csrwr {}, 0x2", inout(reg) euen => _);
    }
    crate::mm::enter_user_mm(user_satp, id);

    // crate::arch::mm::prepare_user_tlb();
    // crate::arch::mm::la_app_init_mem(user_satp); //改为在restore中设置
    trace!("trap_return: going to user mode, satp = 0x{:x}", user_satp);
    extern "C" {
        fn __alltraps();
        fn __restore();
    }
    // la64因为是先切换特权级再跳，切换特权级时会自动关闭内存窗口可用性，不需要用跳板，restore直接跳转即可
    let restore = __restore as *const() as usize;
    // 1_001000_0000_0000_0000_0000 访存指令地址错例外
    //println!("[kernel] calling __restore, address: 0x{:x}", restore);

    unsafe {
        asm!("csrwr {}, 0x18", inout(reg) id => _); // 设置asid
        asm!(
            "dbar 0",
            "jr {restore}",
            restore = in(reg) restore,
            in("$a0") trap_cx_ptr,
            in("$a1") user_satp,
            options(noreturn)
        );
    }
}

pub use context::TrapContext;

pub fn current_trap_cx_user_va() -> usize {
    current_task().unwrap().kernel_stack_top() - KERNEL_STACK_SIZE
}

pub fn trap_cx_va_by_kernel_stack(kernel_stack: &KernelStack) -> usize {
    let kernel_stack_top = kernel_stack.get_top();
    kernel_stack_top - KERNEL_STACK_SIZE
}
