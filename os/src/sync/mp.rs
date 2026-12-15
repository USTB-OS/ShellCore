//! 由自旋锁保护的共享数据。
use spin::{Mutex, MutexGuard};
pub struct MPSafeCell<T> {
    /// inner data
    inner: Mutex<T>,
}

impl<T> MPSafeCell<T> {
    // 现已支持多核
    pub fn new(value: T) -> Self {
        Self {
            inner: Mutex::new(value),
        }
    }
    /// 当数据已经被其他线程访问时，调用此函数会忙等待，直到数据可用
    pub fn exclusive_access(&self) -> MutexGuard<'_, T> {
        self.inner.lock()
    }
}

pub type MPSafeGuard<'a, T> = MutexGuard<'a, T>;
