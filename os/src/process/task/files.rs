use crate::fs::{File, OpenFlags, Stderr, Stdin, Stdout};
use alloc::{sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering};

bitflags::bitflags! {
    pub struct FdFlags: usize {
        const CLOEXEC  = 0o2000000;
    }
}
#[derive(Clone)]
pub struct FileDescriptorTable {
    pub fds: Vec<FileDescriptor>,
    pub next_fd: usize,
}
impl FileDescriptorTable {
    pub const DEFAULT_LIMIT: usize = 1024;
    pub fn empty() -> Self {
        Self {
            fds: Vec::new(),
            next_fd: 0,
        }
    }
    pub fn new() -> Self {
        let mut fds = Vec::new();
        fds.push(FileDescriptor::new(Arc::new(Stdin), FdFlags::empty(), 0));
        fds.push(FileDescriptor::new(
            Arc::new(Stdout),
            FdFlags::empty(),
            OpenFlags::WRONLY.bits() as usize,
        ));
        fds.push(FileDescriptor::new(
            Arc::new(Stderr),
            FdFlags::empty(),
            OpenFlags::WRONLY.bits() as usize,
        ));
        Self { fds, next_fd: 3 }
    }
    pub fn alloc_fd(&mut self, nofile_limit: usize) -> Option<usize> {
        let effective_limit = nofile_limit.min(Self::DEFAULT_LIMIT);
        let search_end = self.fds.len().min(effective_limit);
        if let Some(fd) = (0..search_end).find(|fd| self.fds[*fd].is_available()) {
            self.fds[fd] = FileDescriptor::reserved();
            return Some(fd);
        }
        if self.fds.len() >= effective_limit {
            return None;
        }
        let fd = self.fds.len();
        self.fds.push(FileDescriptor::reserved());
        Some(fd)
    }
    pub fn ensure_slots(&mut self, target_len: usize, nofile_limit: usize) -> bool {
        if target_len > nofile_limit.min(Self::DEFAULT_LIMIT) {
            return false;
        }
        while self.fds.len() < target_len {
            self.fds.push(FileDescriptor::empty());
        }
        true
    }
    pub fn set_fd(&mut self, fd: usize, file: Arc<dyn File>, flags: FdFlags, status: usize) {
        debug_assert!(fd < self.fds.len());
        self.fds[fd] = FileDescriptor::new(file, flags, status);
    }
    pub fn clear_fd(&mut self, fd: usize) {
        self.fds[fd] = FileDescriptor::empty();
    }
}
/// 描述符标志独立，打开状态随 dup 和 fork 共享。空槽和预留槽无需分配。
#[derive(Clone)]
pub struct FileDescriptor {
    pub file: Option<Arc<dyn File>>,
    pub flags: FdFlags,
    status: Option<Arc<AtomicUsize>>,
    reserved: bool,
}
impl FileDescriptor {
    pub fn empty() -> Self {
        Self {
            file: None,
            flags: FdFlags::empty(),
            status: None,
            reserved: false,
        }
    }

    pub fn new(file: Arc<dyn File>, flags: FdFlags, status: usize) -> Self {
        // 创建、排他打开、截断和关闭时执行的标志不属于持续的文件状态。
        let transient = FdFlags::CLOEXEC.bits()
            | (OpenFlags::CREATE | OpenFlags::TRUNC).bits() as usize
            | 0o200; // O_EXCL
        let status = status & !transient;
        Self {
            file: Some(file),
            flags,
            status: Some(Arc::new(AtomicUsize::new(status))),
            reserved: false,
        }
    }

    pub fn reserved() -> Self {
        Self {
            reserved: true,
            ..Self::empty()
        }
    }
    pub fn is_available(&self) -> bool {
        self.file.is_none() && !self.reserved
    }

    pub(crate) fn duplicate(&self, flags: FdFlags) -> Self {
        Self {
            flags,
            ..self.clone()
        }
    }

    pub(crate) fn status(&self) -> usize {
        self.status
            .as_ref()
            .map_or(0, |status| status.load(Ordering::Relaxed))
    }

    /// 只更新指定标志，避免 FIONBIO 覆盖并发修改的 O_APPEND。
    pub(crate) fn update_status(&self, mask: usize, value: usize) {
        if let Some(status) = &self.status {
            let _ = status.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                Some((old & !mask) | (value & mask))
            });
        }
    }
}
