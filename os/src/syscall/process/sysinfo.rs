use super::*;

pub fn sys_sysinfo(sysinfo_ptr: usize) -> isize {
    if sysinfo_ptr == 0 {
        return EFAULT.as_isize();
    }
    let mm = current_user_mm();
    let sysinfo = Sysinfo {
        uptime: 1000,
        loads: [0, 0, 0],
        totalram: 128 * 1024 * 1024,
        freeram: 64 * 1024 * 1024,
        sharedram: 0,
        bufferram: 0,
        totalswap: 0,
        freeswap: 0,
        procs: 2,
        pad: 0,
        _pad_high: 0,
        totalhigh: 0,
        freehigh: 0,
        mem_unit: 1,
        _pad: 0,
    };
    if write_user(&mm, sysinfo_ptr as *mut Sysinfo, sysinfo).is_err() {
        return EFAULT.as_isize();
    }

    // 返回 0 表示获取成功！
    0
}
