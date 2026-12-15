use super::get_time_ms;
use crate::process::SignalFlags;
use alloc::{collections::BTreeMap, vec::Vec};
use lazy_static::lazy_static;
use spin::Mutex;

lazy_static! {
    pub static ref TIMER_MANAGER: Mutex<TimerManager> = Mutex::new(TimerManager::new());
}

/// 检查到期的闹钟，并向相关进程发送 SIGALRM 信号
pub(crate) fn check_timers() {
    let current_ms = get_time_ms();
    let expired_pids = TIMER_MANAGER.lock().tick(current_ms);
    crate::process::check_posix_timers();

    for pid in expired_pids {
        if let Some(process) = crate::task::get_process(pid) {
            let tasks = crate::process::registry::threads(process.getpid());
            for task in tasks {
                task.queue_signal(SignalFlags::SIGALRM);
            }
        }
    }
}

pub struct TimerManager {
    // 正向索引：到期时间(ms) -> 挂在该时间点的进程 PID 列表
    events: BTreeMap<usize, Vec<usize>>,
    // 反向索引：进程 PID -> 它当前的闹钟到期时间(ms)
    pid_map: BTreeMap<usize, usize>,
}

impl TimerManager {
    pub fn new() -> Self {
        Self {
            events: BTreeMap::new(),
            pid_map: BTreeMap::new(),
        }
    }

    /// 取消闹钟的核心逻辑，O(log N) 复杂度
    pub fn cancel_alarm(&mut self, pid: usize) -> usize {
        // 1. O(log N) 极速找到进程对应的闹钟时间
        if let Some(expire_ms) = self.pid_map.remove(&pid) {
            // 2. 去事件树里把它删掉
            if let Some(pids) = self.events.get_mut(&expire_ms) {
                // retain 保留不等于该 pid 的元素
                pids.retain(|&x| x != pid);
                // 如果这个时间点没有其他闹钟了，把空节点也干掉，防止内存泄露
                if pids.is_empty() {
                    self.events.remove(&expire_ms);
                }
            }
            return expire_ms;
        }
        0 // 没有旧闹钟
    }

    /// 设置闹钟
    pub fn set_alarm(&mut self, pid: usize, current_ms: usize, delay_ms: usize) -> usize {
        // 先注销
        let old_expire_ms = self.cancel_alarm(pid);
        if delay_ms > 0 {
            let new_expire = current_ms + delay_ms;
            self.events.entry(new_expire).or_default().push(pid);
            self.pid_map.insert(pid, new_expire);
        }

        if old_expire_ms > current_ms {
            old_expire_ms - current_ms
        } else {
            0
        }
    }

    /// 时钟中断调用：只收集数据，绝不碰 PCB！
    pub fn tick(&mut self, current_ms: usize) -> Vec<usize> {
        let mut expired_pids = Vec::new();

        while let Some((&expire_ms, _)) = self.events.first_key_value() {
            if expire_ms <= current_ms {
                // 弹出整批到期的 PID
                let pids = self.events.pop_first().unwrap().1;
                for pid in &pids {
                    // 同步清理反向索引
                    self.pid_map.remove(pid);
                }
                expired_pids.extend(pids);
            } else {
                break;
            }
        }

        expired_pids
    }
}
