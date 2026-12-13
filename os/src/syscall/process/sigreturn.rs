use super::*;

/// 信号处理完成后的恢复
pub fn sys_sigreturn() -> isize {
    warn!("[SIG_RET] ENTERED sys_sigreturn!");

    let task = current_task().unwrap();
    let mut inner = task.inner_exclusive_access();
    #[cfg(target_arch = "riscv64")]
    {
        let trap_cx = inner.get_trap_cx();
        warn!(
            "[SIG_RET TP] tid={} tp=0x{:x} pc=0x{:x} sp=0x{:x} ra=0x{:x} a0=0x{:x}",
            task.gettid(),
            trap_cx.x[4],
            trap_cx.get_rt(),
            trap_cx.get_sp(),
            trap_cx.x[1],
            trap_cx.get_a0()
        );
    }
    // 验证长度一致
    assert_eq!(
        inner.trap_ctx_backup.len(),
        inner.signal_mask_backup.len(),
        "Trap context backup and signal mask backup should be in sync"
    );
    assert_eq!(
        inner.trap_ctx_backup.len(),
        inner.signal_user_context_backup.len(),
        "Trap context backup and user signal context backup should be in sync"
    );
    if let Some(ret) = crate::process::restore_signal_context(&mut inner) {
        ret
    } else {
        // 不应没有备份
        error!("sys_sigreturn: No trap context backup found!");
        EPERM.as_isize()
    }
}
