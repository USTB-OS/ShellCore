//! 线程退出或成功 exec 时，处理用户注册的非 PI robust futex。
use crate::mm::{pin_user_writable, read_user, MemorySet};
use core::sync::atomic::{AtomicU32, Ordering};

type Head = [usize; 3]; // next, signed futex_offset, list_op_pending
pub(crate) const HEAD_SIZE: usize = core::mem::size_of::<Head>();
const LIST_LIMIT: usize = 2048;
const WAITERS: u32 = 1 << 31;
const OWNER_DIED: u32 = 1 << 30;
const TID_MASK: u32 = OWNER_DIED - 1;

pub(crate) fn cleanup(mm: &MemorySet, head: usize, tid: usize) {
    if head == 0 {
        return;
    }
    let Ok([mut entry, offset, pending]) = read_user(mm, head as *const Head) else {
        return;
    };
    // 用户链表可能损坏或成环。最低位标记 PI，遍历时跳过这些锁。
    for _ in 0..LIST_LIMIT {
        let node = entry & !1;
        if node == 0 || node == head {
            break;
        }
        let Ok(next) = read_user(mm, node as *const usize) else {
            break;
        };
        if entry == node && node != pending & !1 {
            release(mm, node, offset as isize, tid as u32, false);
        }
        entry = next;
    }
    if pending != 0 && pending & 1 == 0 {
        release(mm, pending, offset as isize, tid as u32, true);
    }
}

fn release(mm: &MemorySet, node: usize, offset: isize, tid: u32, pending: bool) {
    let Some(addr) = node.checked_add_signed(offset) else {
        return;
    };
    if addr & 3 != 0 {
        return;
    }
    let Ok(mut pin) = pin_user_writable(mm, addr as *mut u8, 4) else {
        return;
    };
    // 对齐的 u32 不跨页。固定页帧直到 CAS 完成，避免覆盖已经更换的持有者。
    let ptr = pin.segments_mut().next().unwrap().as_mut_ptr();
    let word = unsafe { AtomicU32::from_ptr(ptr.cast()) };
    let result = word.fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
        (old & TID_MASK == tid).then_some((old & WAITERS) | OWNER_DIED)
    });
    let needs_wake = match result {
        Ok(old) => old & WAITERS != 0,
        Err(old) => pending && old & TID_MASK == 0,
    };
    if needs_wake {
        if let Some(key) = mm.futex_key(addr, false) {
            super::wake(key, 1, u32::MAX);
        }
    }
}
