//! 读写指定地址空间中的用户数据，支持跨页访问、缺页重试与写时复制。
//!
//! 访问期间通过 `UserBufferSegment` 持有用户页的帧引用，避免释放页表锁后
//! 物理页被回收。静态 trampoline 页只允许读取，无需持有帧引用。

use super::{
    pte::PageTableEntry, MapArea, MapPermission, MemorySet, PageSize, PhysAddr, UserBuffer,
    UserBufferSegment, VirtAddr, VirtPageNum,
};
use crate::arch::config::{PAGE_SIZE, USER_TRAMPOLINE};
use crate::syscall::errno::Errno;
use alloc::{string::String, sync::Arc, vec, vec::Vec};

fn is_static_user_trampoline(vpn: VirtPageNum, pte: PageTableEntry, page_size: PageSize) -> bool {
    extern "C" {
        fn strampoline();
    }

    let trampoline_vpn = VirtAddr::from(USER_TRAMPOLINE).std_floor();
    let trampoline_ppn =
        PhysAddr::from(strampoline as *const () as usize & !crate::CACHED_KERNEL_BASE).std_floor();
    vpn == trampoline_vpn
        && pte.ppn() == trampoline_ppn
        && page_size == PageSize::Page4K
        && !pte.writable()
}

enum PinResult<T> {
    Pinned(T),
    NeedsFault,
    Retry,
    Invalid,
}

const MAX_TRANSIENT_USER_PIN_RETRIES: usize = 8;

#[inline]
fn area_allows_user_access(permission: MapPermission, write: bool) -> bool {
    permission.contains(MapPermission::U)
        && if write {
            permission.contains(MapPermission::W)
        } else {
            permission.contains(MapPermission::R)
        }
}

#[inline]
fn pte_allows_user_access(pte: PageTableEntry, write: bool) -> bool {
    pte.is_valid()
        && pte.user_accessible()
        && if write {
            pte.writable()
        } else {
            pte.readable()
        }
}

/// 获取用户空间虚拟地址对应的缓冲区。
///
/// 当前为 areas.read() -> area.read() -> page_table.read() 的读锁访问。
fn pin_user_segment(
    mm: &MemorySet,
    va: VirtAddr,
    end: usize,
    write: bool,
) -> PinResult<(UserBufferSegment, usize)> {
    if va.0 >= end {
        return PinResult::Invalid;
    }

    let vpn = va.std_floor();
    let areas = mm.areas.read();
    let area = areas
        .range(..=vpn)
        .next_back()
        .map(|(_, area)| Arc::clone(area));

    let Some(area) = area else {
        // The user trampoline is intentionally not represented by a VMA.  It
        // is the sole untracked mapping accepted by the generic user-buffer
        // API, and only for read access.
        let page_table = mm.page_table.read();
        let Some((pte, page_size)) = page_table.translate_and_get_size(vpn) else {
            return PinResult::Invalid;
        };
        if write {
            return PinResult::Invalid;
        }
        if !pte_allows_user_access(pte, false) || !is_static_user_trampoline(vpn, pte, page_size) {
            return if pte.is_valid() {
                PinResult::Retry
            } else {
                PinResult::Invalid
            };
        }
        let offset = va.actual_page_offset(page_size);
        let count = core::cmp::min(page_size.size() - offset, end - va.0);
        return match unsafe {
            UserBufferSegment::from_untracked_phys(pte.ppn(), page_size, offset, count)
        } {
            Some(segment) => PinResult::Pinned((segment, count)),
            None => PinResult::Invalid,
        };
    };

    let area = area.read();
    if !area.contains(vpn) {
        // The predecessor VMA changed while the tree lookup was being made.
        return PinResult::Retry;
    }
    let permission = area.get_map_permission();
    let frame_backed = area.is_frame_backed_mapping();
    // `area` is already a VersionedAreaReadGuard.  Use the guarded MapArea
    // directly: calling VersionedArea::frame_for_vpn here would attempt to
    // lock the same non-reentrant mutex a second time.
    let frame = MapArea::frame_for_vpn(&area, vpn);
    let page_table = mm.page_table.read();
    let Some((pte, page_size)) = page_table.translate_and_get_size(vpn) else {
        return if frame.is_none() && frame_backed && area_allows_user_access(permission, write) {
            PinResult::NeedsFault
        } else if frame_backed {
            PinResult::Retry
        } else {
            PinResult::Invalid
        };
    };

    if !area_allows_user_access(permission, write) || !pte.user_accessible() {
        return PinResult::Invalid;
    }
    let Some(frame) = frame else {
        // A valid PTE without a tracked frame is not a user-page pin.  This
        // can be a transient replacement window, but must never become a bare
        // PPN direct-map pointer.
        return if frame_backed {
            PinResult::Retry
        } else {
            PinResult::Invalid
        };
    };
    if frame.page_size != page_size || frame.ppn != pte.ppn() {
        return if frame_backed {
            PinResult::Retry
        } else {
            PinResult::Invalid
        };
    }

    if !pte_allows_user_access(pte, write) {
        // A writable VMA with a present read-only PTE is the normal COW case.
        // Let the current task resolve it once, then validate from scratch.
        return if write && frame_backed && permission.contains(MapPermission::W) {
            PinResult::NeedsFault
        } else {
            PinResult::Invalid
        };
    }

    let offset = va.actual_page_offset(page_size);
    let count = core::cmp::min(page_size.size() - offset, end - va.0);
    match UserBufferSegment::from_frame(frame, offset, count) {
        Some(segment) => PinResult::Pinned((segment, count)),
        None => PinResult::Invalid,
    }
}

/// 获取一段用户缓冲区
fn pin_user_range_once(
    mm: &MemorySet,
    start: usize,
    len: usize,
    write: bool,
) -> PinResult<Vec<UserBufferSegment>> {
    let Some(end) = start.checked_add(len) else {
        return PinResult::Invalid;
    };
    if len == 0 {
        return PinResult::Pinned(Vec::new());
    }
    let mut cursor = start;
    let mut result = Vec::new();
    while cursor < end {
        match pin_user_segment(mm, VirtAddr::from(cursor), end, write) {
            PinResult::Pinned((segment, count)) if count != 0 => {
                result.push(segment);
                cursor += count;
            }
            PinResult::Pinned((_, _)) => return PinResult::Invalid,
            PinResult::NeedsFault => return PinResult::NeedsFault,
            PinResult::Retry => return PinResult::Retry,
            PinResult::Invalid => return PinResult::Invalid,
        }
    }

    PinResult::Pinned(result)
}

fn handle_fault_in_range(mm: &MemorySet, start: usize, len: usize, write: bool) -> bool {
    // A generic kernel copy can target a remote mm and can be called while
    // the current task's inner lock is held.  Fault-in is VMA-based and does
    // not need an architectural stack pointer because stacks are fixed sparse
    // VMAs rather than grow-down mappings.
    if write {
        mm.ensure_writable_user_range(start, len)
    } else {
        mm.ensure_readable_user_range(start, len)
    }
}

/// VMA 或页表并发变化时重试。缺页和写时复制需要先补页，再重新验证权限。
fn pin_with_retry<T>(
    mm: &MemorySet,
    start: usize,
    len: usize,
    write: bool,
    mut attempt: impl FnMut() -> PinResult<T>,
) -> Option<T> {
    let mut retries = 0;
    let mut faults = 0;
    loop {
        match attempt() {
            PinResult::Pinned(value) => return Some(value),
            PinResult::NeedsFault => {
                faults += 1;
                if faults > MAX_TRANSIENT_USER_PIN_RETRIES
                    || !handle_fault_in_range(mm, start, len, write)
                {
                    return None;
                }
                retries = 0;
            }
            PinResult::Retry if retries < MAX_TRANSIENT_USER_PIN_RETRIES => retries += 1,
            PinResult::Retry | PinResult::Invalid => return None,
        }
    }
}

fn pin_user_range(
    mm: &MemorySet,
    start: usize,
    len: usize,
    write: bool,
) -> Result<UserBuffer, Errno> {
    pin_with_retry(mm, start, len, write, || {
        pin_user_range_once(mm, start, len, write)
    })
    .map(UserBuffer::new)
    .ok_or(Errno::EFAULT)
}

/// 固定可供内核读取的用户缓冲区，直到返回的 UserBuffer 被释放。
pub fn pin_user_readable(mm: &MemorySet, ptr: *const u8, len: usize) -> Result<UserBuffer, Errno> {
    pin_user_range(mm, ptr as usize, len, false)
}

/// 固定可供内核写入的用户缓冲区，必要时先完成写时复制。
pub fn pin_user_writable(mm: &MemorySet, ptr: *mut u8, len: usize) -> Result<UserBuffer, Errno> {
    pin_user_range(mm, ptr as usize, len, true)
}

/// 在产生副作用前预检可读性。返回时释放页帧引用，实际访问仍需检查结果。
pub fn prepare_user_read(mm: &MemorySet, ptr: usize, len: usize) -> Result<(), Errno> {
    pin_user_readable(mm, ptr as *const u8, len).map(drop)
}

/// 在产生副作用前预检可写性。返回时释放页帧引用，实际访问仍需检查结果。
pub fn prepare_user_write(mm: &MemorySet, ptr: usize, len: usize) -> Result<(), Errno> {
    pin_user_writable(mm, ptr as *mut u8, len).map(drop)
}

/// 用户字符串读取失败的原因，由调用方根据参数语义转换为 errno。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserCStringError {
    Invalid,
    TooLong,
}

/// 逐页读取以 NUL 结尾的字符串。max_len 按字节计算，不含末尾的 NUL。
/// 每次只固定一段，避免为短字符串分配页段数组或要求结束符之后的页可读。
pub fn read_user_string(
    mm: &MemorySet,
    ptr: *const u8,
    max_len: usize,
) -> Result<String, UserCStringError> {
    if ptr as isize <= 0 {
        return Err(UserCStringError::Invalid);
    }

    let mut string = String::with_capacity(64);
    let mut va = ptr as usize;
    let mut copied = 0usize;
    // Scan one extra byte so callers can accept an exactly `max_len` byte
    // string while recognizing an unterminated or longer input.
    let scan_limit = max_len.checked_add(1).ok_or(UserCStringError::TooLong)?;

    while copied < scan_limit {
        let page_remaining = PAGE_SIZE - (va & (PAGE_SIZE - 1));
        let chunk_len = core::cmp::min(page_remaining, scan_limit - copied);
        let end = va.checked_add(chunk_len).ok_or(UserCStringError::Invalid)?;
        let (segment, segment_len) = pin_with_retry(mm, va, chunk_len, false, || {
            pin_user_segment(mm, VirtAddr::from(va), end, false)
        })
        .filter(|(_, count)| *count > 0)
        .ok_or(UserCStringError::Invalid)?;
        let bytes = &segment[..];
        let take = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        if copied > max_len || take > max_len - copied {
            return Err(UserCStringError::TooLong);
        }
        let prefix = &bytes[..take];
        if prefix.is_ascii() {
            // ASCII is valid UTF-8, so the common pathname case can append a
            // complete page fragment with one allocation-aware copy.
            string.push_str(unsafe { core::str::from_utf8_unchecked(prefix) });
        } else {
            string.reserve(take);
            for &byte in prefix {
                // Keep the legacy byte-to-char conversion semantics.  VFS
                // pathname validation remains responsible for rejecting names
                // it cannot represent safely.
                string.push(byte as char);
            }
        }

        if take != bytes.len() {
            return Ok(string);
        }

        va = va
            .checked_add(segment_len)
            .ok_or(UserCStringError::Invalid)?;
        copied = copied
            .checked_add(segment_len)
            .ok_or(UserCStringError::TooLong)?;
    }

    Err(UserCStringError::TooLong)
}

/// 读取一个允许任意位模式的用户 ABI 值，支持跨页和未对齐地址。
pub fn read_user<T: zerocopy::FromBytes>(mm: &MemorySet, ptr: *const T) -> Result<T, Errno> {
    let len = core::mem::size_of::<T>();
    let buffer = pin_user_readable(mm, ptr.cast(), len)?;
    if let [segment] = buffer.buffers.as_slice() {
        return T::read_from_bytes(segment).map_err(|_| Errno::EFAULT);
    }
    let mut data = vec![0u8; len];
    buffer.read(&mut data);
    T::read_from_bytes(&data).map_err(|_| Errno::EFAULT)
}

/// 将用户 ABI 值写回指定地址空间。写入前先固定整个范围。
pub fn write_user<T: zerocopy::IntoBytes + zerocopy::Immutable>(
    mm: &MemorySet,
    ptr: *mut T,
    value: T,
) -> Result<(), Errno> {
    let len = core::mem::size_of::<T>();
    let mut buffer = pin_user_writable(mm, ptr.cast(), len)?;
    buffer.write(value.as_bytes());
    Ok(())
}
