use super::*;
impl TaskStruct {
    pub(super) fn install_exec_image(
        self: &Arc<Self>,
        elf_file: FileMapping,
        args: Vec<String>,
        envs: Vec<String>,
        executable_path: String,
        on_main_hart: bool,
    ) -> Result<(), isize> {
        // 尝试获取 exec/clone 互斥锁，期间会检查 SIGKILL
        // guard 会在函数返回时自动释放
        let exec_guard: ExecUpdateGuard = match self.wait_exec_update_lock() {
            Ok(guard) => guard,
            Err(()) => return Err(Errno::EINTR.as_isize()),
        };

        let cwd = self.fs().exclusive_access().get_pwd();
        let mut has_interp = false;
        let Some((
            memory_set,
            _heap_bottom,
            user_sp,
            final_entry_point,
            main_entry_point,
            phdr_addr,
            phnum,
            phent,
            interp_base,
        )) = MemorySet::from_elf_file_with_interp_loader(elf_file, |interp_path| {
            open_file(cwd.clone(), interp_path, OpenFlags::RDONLY, 0)
                .ok()
                .map(|inode| {
                    has_interp = true;
                    FileMapping::new(inode.inode().clone(), false)
                })
        })
        else {
            return Err(Errno::ENOEXEC.as_isize());
        };

        let trap_cx_addr = self.inner_exclusive_access().thread.trap_ctx;
        let kernel_stack_top = trap_cx_addr;
        let (user_sp, argv_base) = stack::build(
            &memory_set,
            user_sp,
            &args,
            &envs,
            stack::StackLayout {
                main_entry_point,
                phdr_addr,
                phnum,
                phent,
                interp_base: if has_interp { interp_base } else { None },
            },
        )?;
        let mut trap_cx = TrapContext::app_init_context(
            final_entry_point,
            user_sp,
            kernel_token(),
            kernel_stack_top,
            trap_handler as *const () as usize,
        );
        trap_cx.set_a0(args.len());
        trap_cx.set_a1(argv_base);

        let siblings = crate::process::signal::terminate_siblings(self);
        // 等待快照中的线程全部退出
        for sibling in siblings {
            while tid2task(sibling.gettid()).is_some() {
                if crate::process::signal::has_pending_sigkill(self) {
                    return Err(Errno::EINTR.as_isize());
                }
                crate::process::suspend_current_and_run_next();
            }
        }

        let (files, vfork_completion, old_mm, robust_list) = {
            let mut inner = self.inner_exclusive_access();
            // 在一个临界区内清空 mm/signal 前再次检查 SIGKILL，
            // 避免信号被吞掉。
            if inner_has_pending_sigkill(&inner) {
                return Err(Errno::EINTR.as_isize());
            }
            #[cfg(target_arch = "riscv64")]
            crate::mm::replace_current_mm(inner.resources.mm.as_deref(), Some(&memory_set));
            let old_signal = inner.signals.signal.clone();
            inner.thread.trap_ctx = trap_cx_addr;
            let old_mm = inner.resources.mm.replace(Arc::new(memory_set));
            let robust_list = core::mem::take(&mut inner.lifecycle.robust_list);
            inner.sched.on_main_hart = on_main_hart;
            inner.resources.exe_path = executable_path;
            inner.signals.signal = Arc::new(MPSafeCell::new(Signal::fork_from(
                &old_signal.exclusive_access(),
            )));
            inner.signals.signal_hand = Arc::new(MPSafeCell::new(SigHand::new()));
            inner.signals.pending = Sigpending::new();
            inner.signals.signal_interrupted = false;
            inner.signals.sigsuspend_saved_mask = None;
            inner.signals.signal_mask_backup.clear();
            inner.signals.trap_ctx_backup.clear();
            inner.signals.signal_user_context_backup.clear();
            inner.signals.signal_alt_stack = crate::process::signal::SignalAltStack::default();
            inner.signals.term_signal = None;
            inner.signals.frozen = false;
            inner.lifecycle.clear_child_tid = 0;
            let vfork_completion = inner.lifecycle.vfork_completion.take();
            inner.lifecycle.start_time = get_time_us() as u64;
            if let Some(argv0) = args.first() {
                inner.lifecycle.set_name(argv0);
            }
            *inner.get_trap_cx() = trap_cx;
            (inner.resources.files.clone(), vfork_completion, old_mm, robust_list)
        };
        if let Some(mm) = old_mm {
            crate::process::futex::robust::cleanup(&mm, robust_list, self.gettid());
        }
        {
            let mut files = files.exclusive_access();
            let mut cloexec_files = Vec::new();
            for fd in 0..files.fds.len() {
                if files.fds[fd].flags.contains(FdFlags::CLOEXEC) {
                    if let Some(file) = files.fds[fd].file.take() {
                        cloexec_files.push(file);
                    }
                    files.clear_fd(fd);
                }
            }
            drop(files);
            drop(cloexec_files);
        }

        if let Some(completion) = vfork_completion {
            completion.complete();
        }
        Ok(())
    }
}
