use super::*;

pub fn sys_uname(uts: *mut UtsName) -> isize {
    let mm = current_user_mm();
    let mut uts_name = {
        if let Some(u) = try_translated_read(&mm, uts) {
            u
        } else {
            return EFAULT.as_isize();
        }
    };

    // 读取当前进程的 personality，检查 UNAME26 标志
    let task = current_task().unwrap();
    let persona = task.inner_exclusive_access().personality;
    drop(task);
    const UNAME26: usize = 0x0020000;
    let uname26 = persona & UNAME26 != 0;

    // 填充系统信息
    let sysname = b"Linux";
    let nodename = b"ShellCore";
    let version = b"5.10.0";
    #[cfg(target_arch = "riscv64")]
    let machine = b"riscv64";
    #[cfg(target_arch = "loongarch64")]
    let machine = b"loongarch64";
    let domainname = b"shell.core";

    // UNAME26: release 字段只保留前 3 个 '.' 分隔的版本段
    let full_release = b"5.10.0-ShellCore";
    let release: &[u8] = if uname26 {
        // 找第 3 个 '.' 出现的位置，或直接到字符串末尾
        let mut dot_count = 0;
        let mut cut_pos = full_release.len();
        for (i, &ch) in full_release.iter().enumerate() {
            if ch == b'.' {
                dot_count += 1;
                if dot_count == 3 {
                    cut_pos = i;
                    break;
                }
            }
        }
        // 如果不足 3 个 '.'，保留全部
        &full_release[..cut_pos]
    } else {
        full_release
    };

    fill_uts_field(&mut uts_name.sysname, sysname);
    fill_uts_field(&mut uts_name.nodename, nodename);
    fill_uts_field(&mut uts_name.release, release);
    fill_uts_field(&mut uts_name.version, version);
    fill_uts_field(&mut uts_name.machine, machine);
    fill_uts_field(&mut uts_name.domainname, domainname);
    if !try_translated_write(&mm, uts, uts_name) {
        return EFAULT.as_isize();
    }

    0
}
