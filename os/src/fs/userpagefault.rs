use super::{File, PollEvents, PollQueue, Stat};
use crate::fs::OpenFlags;
use crate::mm::{pin_user_readable, pin_user_writable, read_user, write_user, UserBuffer};
use crate::process::scheduler::wait::block_current_and_run_next_if;
use crate::process::task::TaskStruct;
use crate::process::wake_up_task;
use crate::sync::WaitQueue;
use crate::syscall::errno::Errno;
use alloc::sync::Arc;
use alloc::vec::Vec;
use spin::Mutex;

// struct uffdio_api { api: u64, features: u64, ioctls: u64 }  → 24 bytes
// struct uffdio_range { start: u64, len: u64 }                → 16 bytes
// struct uffdio_register { range(16), mode: u64, ioctls: u64 } → 32 bytes
// struct uffdio_copy { dst: u64, src: u64, len: u64, mode: u64, copy: i64 } → 40 bytes

const UFFDIO_API: u32 = 0xC018AA3F;
const UFFDIO_REGISTER: u32 = 0xC020AA00;
const UFFDIO_COPY: u32 = 0xC028AA03;

/// struct uffd_msg (packed, 24 bytes for pagefault event)
///   u8  event     = 0x12 (UFFD_EVENT_PAGEFAULT)
///   u8  reserved1 = 0
///   u16 reserved2 = 0
///   u32 reserved3 = 0
///   u64 flags     = 0  (arg.pagefault.flags)
///   u64 address   = faulting_address  (arg.pagefault.address)
const UFFD_MSG_SIZE: usize = 24;
const UFFD_EVENT_PAGEFAULT: u64 = 0x12;

/// Write a uffd_msg for a pagefault event into the user buffer.
/// Returns the number of bytes written.
fn fill_uffd_msg_pagefault(buf: UserBuffer, fault_addr: usize) -> usize {
    let len = buf.len().min(UFFD_MSG_SIZE);
    let mut i = 0;
    for byte_ref in buf.into_iter() {
        if i >= len {
            break;
        }
        unsafe {
            *byte_ref = match i {
                0 => UFFD_EVENT_PAGEFAULT as u8,                          // event
                1..=7 => 0,  // reserved1, reserved2, reserved3
                8..=15 => 0, // flags (low bytes first)
                16..=23 => ((fault_addr as u64) >> ((i - 16) * 8)) as u8, // address (LE)
                _ => 0,
            };
        }
        i += 1;
    }
    println!(
        "fill uffd_msg: event=0x{:x}, address=0x{:x}, len={}",
        UFFD_EVENT_PAGEFAULT, fault_addr, len
    );
    len
}

struct PendingFault {
    task: Arc<TaskStruct>,
    address: usize,
}

pub struct UserPageFaultInfo {
    pending: Mutex<Option<PendingFault>>,
    // 等待缺页事件的线程们（阻塞在 read(uffd) 上的 handler）
    read_waiters: PollQueue,
    // 已注册的内存区域
    registered_ranges: Mutex<Vec<(usize, usize)>>, // (start, len)
}
impl File for UserPageFaultInfo {
    /// the file readable?
    fn readable(&self) -> bool {
        true
    }
    /// the file writable?
    fn writable(&self) -> bool {
        false
    }
    /// read from the file to buf, return the number of bytes read
    fn read(&self, buf: UserBuffer, nonblock: bool) -> Result<usize, Errno> {
        if buf.len() < UFFD_MSG_SIZE {
            return Err(Errno::EINVAL);
        }
        while self.pending.lock().is_none() {
            if nonblock {
                return Err(Errno::EAGAIN);
            }
            if crate::process::check_pending_signal() {
                return Err(Errno::EINTR);
            }
            if block_current_and_run_next_if(&self.read_waiters, || self.pending.lock().is_none()) {
                self.read_waiters
                    .exclusive_access()
                    .remove_by_tid(crate::task::current_task().unwrap().gettid());
            }
        }
        // 缺页已发生：读取 faulting_address，构造 uffd_msg 写入用户缓冲区
        let fault_addr = self.pending.lock().as_ref().ok_or(Errno::EAGAIN)?.address;
        Ok(fill_uffd_msg_pagefault(buf, fault_addr))
    }
    fn write(&self, _buf: UserBuffer, _flags: OpenFlags) -> Result<usize, Errno> {
        Err(Errno::EBADF)
    }

    /// get the stat of the file
    fn get_stat(&self) -> super::Stat {
        super::Stat {
            dev: 0,
            ino: 0,
            mode: 0o444, // 只读权限
            nlink: 1,
            uid: 0,
            gid: 0,
            rdev: 0,
            __pad: 0,
            size: 0,
            blksize: 0,
            __pad2: 0,
            blocks: 0,
            atime_sec: 0,
            atime_nsec: 0,
            mtime_sec: 0,
            mtime_nsec: 0,
            ctime_sec: 0,
            ctime_nsec: 0,
            __unused: [0; 2],
        }
    }
    //顶层read直接处理非阻塞读取
    fn poll(&self, interests: PollEvents) -> PollEvents {
        interests.ready(self.pending.lock().is_some(), false)
    }

    fn poll_wait_queues(&self, interests: PollEvents) -> Vec<PollQueue> {
        if interests.contains(PollEvents::IN) {
            alloc::vec![self.read_waiters.clone()]
        } else {
            Vec::new()
        }
    }

    fn ioctl(&self, request: u32, argp: usize, mm: &crate::mm::MemorySet) -> Result<usize, Errno> {
        match request {
            UFFDIO_API => {
                let api = read_user(mm, argp as *const u64)?;
                if api != 0xAA {
                    return Err(Errno::EINVAL);
                }
                // features = 0, ioctls = _UFFDIO_REGISTER | _UFFDIO_COPY
                let ioctls: u64 = (1 << _UFFDIO_REGISTER_BIT) | (1 << _UFFDIO_COPY_BIT);
                write_user(mm, (argp + 8) as *mut [u64; 2], [0, ioctls])?;
                Ok(0)
            }
            UFFDIO_REGISTER => {
                let [start, len, mode] = read_user(mm, argp as *const [u64; 3])?;
                if mode & 1 == 0 {
                    return Err(Errno::EINVAL);
                }
                let ioctls = 1u64 << _UFFDIO_COPY_BIT;
                write_user(mm, (argp + 24) as *mut u64, ioctls)?;
                self.registered_ranges
                    .lock()
                    .push((start as usize, len as usize));
                Ok(0)
            }
            UFFDIO_COPY => {
                let [dst, src, len, mode] = read_user(mm, argp as *const [u64; 4])?;
                let mut copied = pin_user_writable(mm, (argp + 32) as *mut u8, 8)?;

                // Do not nest the fault queue lock with a task-inner lock.
                // Clone the task first, then clone its MM under only the short
                // task-inner critical section.
                let faulting_task = {
                    let guard = self.pending.lock();
                    guard.as_ref().map(|fault| fault.task.clone())
                };
                let faulting_mm = faulting_task
                    .and_then(|task| task.mm())
                    .ok_or(Errno::EINVAL)?;

                // 1. 为缺页地址建立物理页映射
                faulting_mm.mmap(
                    dst as usize,
                    core::cmp::max(len as usize, 4096),
                    crate::mm::mmap::MMapProt::PROT_READ | crate::mm::mmap::MMapProt::PROT_WRITE,
                    crate::mm::mmap::MMapFlags::MAP_ANONYMOUS
                        | crate::mm::mmap::MMapFlags::MAP_PRIVATE
                        | crate::mm::mmap::MMapFlags::MAP_FIXED,
                    None,
                    0,
                )?;

                // 2. 从 src 拷贝数据到 dst
                let src_buf = pin_user_readable(mm, src as *const u8, len as usize)?;
                let dst_buf = pin_user_writable(&faulting_mm, dst as *mut u8, len as usize)?;
                if src_buf.read_into_buffer(dst_buf) != len as isize {
                    return Err(Errno::EFAULT);
                }

                // 3. 写回已拷贝字节数
                copied.write(&(len as i64).to_ne_bytes());

                // 4. 唤醒缺页线程
                if mode & 1 == 0 {
                    let mut guard = self.pending.lock();
                    if let Some(task) = guard.take() {
                        drop(guard);
                        wake_up_task(task.task);
                    }
                }
                Ok(len as usize)
            }
            _ => Err(Errno::ENOTTY),
        }
    }
}

const _UFFDIO_REGISTER_BIT: u8 = 0;
const _UFFDIO_COPY_BIT: u8 = 3;

impl UserPageFaultInfo {
    pub(crate) fn covers(&self, address: usize) -> bool {
        self.registered_ranges
            .lock()
            .iter()
            .any(|&(start, len)| address >= start && address - start < len)
    }

    pub(crate) fn notify(&self, task: Arc<TaskStruct>, address: usize) {
        // 保留尚未处理的事件，其他线程重试缺页时再交付。
        let mut pending = self.pending.lock();
        if pending.is_none() {
            *pending = Some(PendingFault { task, address });
            drop(pending);
            crate::process::wake_up_all(&self.read_waiters);
        }
    }

    pub fn new() -> Self {
        Self {
            pending: Mutex::new(None),
            read_waiters: Arc::new(crate::sync::MPSafeCell::new(WaitQueue::new())),
            registered_ranges: Mutex::new(Vec::new()),
        }
    }
}
