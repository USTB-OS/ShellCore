use super::*;
use crate::errno::Errno;
use crate::timer::{get_time_ms, RtcTime};

/// ioctl
/// io设备控制系统调用
/// 虽然loop设备驱动实现好了，但这里部分loop设备操作是伪实现的
pub fn sys_ioctl(fd: usize, request: usize, argp: usize) -> isize {
    //warn!("kernel: sys_ioctl: fd={}, request=0x{:x}, argp=0x{:x}", fd, request, argp);
    let task = current_task().unwrap();
    let files = task.files();
    let fd_table = files.exclusive_access().fds.clone();
    // fd合法性检查
    if fd >= fd_table.len() || fd_table[fd].file.is_none() {
        return EBADF.as_isize();
    }
    let file = fd_table[fd].file.as_ref().unwrap();
    // TTY 属性属于打开的文件对象，而不属于 fd 数字。dup2(pipe, 1) 后 fd 1
    // 已经是 Pipe，必须让 TCGETS 返回 ENOTTY，否则 isatty(1) 会误报为真，
    // BusyBox ls 会向管道输出多列内容，使 `ls | wc -l` 得到错误计数。
    let mut is_tty = file.as_any().is::<crate::fs::Stdin>()
        || file.as_any().is::<crate::fs::Stdout>()
        || file.as_any().is::<crate::fs::Stderr>();
    if !is_tty {
        if let Some(dentry) = file.get_dentry() {
            // 设备节点名包含 tty 或 console 时视为终端。
            let name = dentry.name();
            if name.contains("tty") || name.contains("console") {
                is_tty = true;
            }
        }
    }
    let mm = current_user_mm();
    match request as u32 {
        TCGETS => {
            if !is_tty {
                warn!("[kernel] sys_ioctl: TCGETS request on non-tty fd {}", fd);
                return ENOTTY.as_isize();
            }
            // 返回全局存储的 termios（ECHO 等标志由它控制）
            let t = crate::console::get_termios();
            let termios = Termios {
                c_iflag: t.c_iflag,
                c_oflag: t.c_oflag,
                c_cflag: t.c_cflag,
                c_lflag: t.c_lflag,
                c_line: t.c_line,
                c_cc: t.c_cc,
            };
            if argp != 0 {
                if write_user(&mm, argp as *mut Termios, termios).is_err() {
                    return EFAULT.as_isize();
                }
                0 // 成功
            } else {
                EFAULT.as_isize()
            }
        }
        TIOCGPGRP => {
            if !is_tty {
                warn!("[kernel] sys_ioctl: TIOCGPGRP on non-tty fd {}", fd);
                return ENOTTY.as_isize();
            }
            if argp == 0 {
                return EFAULT.as_isize();
            }
            let foreground_pgrp = tty_foreground_pgrp();
            let pgrp = if foreground_pgrp == 0 {
                task.pgid() as i32
            } else {
                foreground_pgrp
            };
            if write_user(&mm, argp as *mut i32, pgrp).is_err() {
                return EFAULT.as_isize();
            }
            0
        }
        TIOCSPGRP => {
            if !is_tty {
                warn!("[kernel] sys_ioctl: TIOCSPGRP on non-tty fd {}", fd);
                return ENOTTY.as_isize();
            }
            if argp == 0 {
                return EFAULT.as_isize();
            }
            let Ok(new_pgrp) = read_user(&mm, argp as *const i32) else {
                return EFAULT.as_isize();
            };
            if new_pgrp <= 0 {
                return EINVAL.as_isize();
            }
            set_tty_foreground_pgrp(new_pgrp);
            0
        }

        TIOCSCTTY => {
            if !is_tty {
                return ENOTTY.as_isize();
            }
            // 申请将当前终端设为控制终端返回成功
            0
        }
        TIOCGWINSZ => {
            if !is_tty {
                warn!(
                    "[kernel] sys_ioctl: TIOCGWINSZ request on non-tty fd {}",
                    fd
                );
                return ENOTTY.as_isize();
            }
            let winsize = Winsize {
                ws_row: 24,
                ws_col: 80,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            if argp != 0 {
                if write_user(&mm, argp as *mut Winsize, winsize).is_err() {
                    return EFAULT.as_isize();
                }
                0 // 成功
            } else {
                EFAULT.as_isize()
            }
        }
        FIONBIO => {
            let Ok(nonblocking) = read_user(&mm, argp as *const i32) else {
                return EFAULT.as_isize();
            };
            const O_NONBLOCK: usize = 0o4000;
            fd_table[fd].update_status(O_NONBLOCK, if nonblocking != 0 { O_NONBLOCK } else { 0 });
            0
        }
        RTC_RD_TIME => {
            // 获取硬件时间并写给用户
            let time_ms = get_time_ms();
            let sec = (time_ms / 1000) as i32;
            let rtc_time = RtcTime {
                tm_sec: sec % 60,
                tm_min: (sec / 60) % 60,
                tm_hour: (sec / 3600) % 24,
                tm_mday: 1,
                tm_mon: 0,
                tm_year: 126,
                tm_wday: 0,
                tm_yday: 0,
                tm_isdst: 0,
            };
            if argp != 0 {
                if write_user(&mm, argp as *mut RtcTime, rtc_time).is_err() {
                    return EFAULT.as_isize();
                }
                0
            } else {
                EFAULT.as_isize() // 指针错误
            }
        }
        LOOP_CTL_GET_FREE => {
            let manager = &crate::drivers::loopdev::LOOP_DEVICE_MANAGER;
            let free_id = manager.get_free_id();
            if free_id != -1 {
                free_id
            } else {
                EBUSY.as_isize()
            }
        }
        LOOP_SET_FD => {
            let backend_fd = argp;
            if backend_fd >= fd_table.len() || fd_table[backend_fd].file.is_none() {
                return EBADF.as_isize();
            }
            let backend_file = fd_table[backend_fd].file.as_ref().unwrap();
            let backend_inode = match backend_file.get_dentry() {
                Some(d) => d.inode.clone(),
                None => return EINVAL.as_isize(),
            };

            let loop_file = fd_table[fd].file.as_ref().unwrap();
            let dentry = match loop_file.get_dentry() {
                Some(d) => d,
                None => return EINVAL.as_isize(),
            };

            let mut target_id = None;
            if let Some(id_str) = dentry.name().strip_prefix("loop") {
                if let Ok(id) = id_str.parse::<usize>() {
                    target_id = Some(id);
                }
            }

            if let Some(id) = target_id {
                if crate::drivers::loopdev::LOOP_DEVICE_MANAGER
                    .set_backing_file(id, Some(backend_inode))
                {
                    0
                } else {
                    EINVAL.as_isize()
                }
            } else {
                EINVAL.as_isize()
            }
        }
        LOOP_CLR_FD => {
            let loop_file = fd_table[fd].file.as_ref().unwrap();
            let dentry = match loop_file.get_dentry() {
                Some(d) => d,
                None => return EINVAL.as_isize(),
            };

            let mut target_id = None;
            if let Some(id_str) = dentry.name().strip_prefix("loop") {
                if let Ok(id) = id_str.parse::<usize>() {
                    target_id = Some(id);
                }
            }
            if let Some(id) = target_id {
                if crate::drivers::loopdev::LOOP_DEVICE_MANAGER.set_backing_file(id, None) {
                    0
                } else {
                    EINVAL.as_isize()
                }
            } else {
                EINVAL.as_isize()
            }
        }
        LOOP_GET_STATUS64 => {
            let loop_file = fd_table[fd].file.as_ref().unwrap();
            let dentry = match loop_file.get_dentry() {
                Some(d) => d,
                None => return EINVAL.as_isize(),
            };
            let mut target_id = None;
            if let Some(id_str) = dentry.name().strip_prefix("loop") {
                if let Ok(id) = id_str.parse::<usize>() {
                    target_id = Some(id);
                }
            }
            if let Some(id) = target_id {
                if let Some((offset, size)) =
                    crate::drivers::loopdev::LOOP_DEVICE_MANAGER.get_info(id)
                {
                    if argp != 0 {
                        let mut info = LoopInfo64 {
                            lo_device: 0,
                            lo_inode: 0,
                            lo_rdevice: 0,
                            lo_offset: offset as u64,
                            lo_sizelimit: size as u64,
                            lo_number: 0,
                            lo_encrypt_type: 0,
                            lo_encrypt_key_size: 0,
                            lo_flags: 0,
                            lo_file_name: [0; 64],
                            lo_crypt_name: [0; 64],
                            lo_encrypt_key: [0; 32],
                            lo_init: [0; 2],
                        };
                        if write_user(&mm, argp as *mut LoopInfo64, info).is_err() {
                            return EFAULT.as_isize();
                        }
                        0
                    } else {
                        EFAULT.as_isize()
                    }
                } else {
                    ENXIO.as_isize()
                }
            } else {
                ENOTTY.as_isize()
            }
        }
        BLKGETSIZE64 => {
            let loop_file = fd_table[fd].file.as_ref().unwrap();
            let dentry = match loop_file.get_dentry() {
                Some(d) => d,
                None => return EINVAL.as_isize(),
            };
            let mut target_id = None;
            if let Some(id_str) = dentry.name().strip_prefix("loop") {
                if let Ok(id) = id_str.parse::<usize>() {
                    target_id = Some(id);
                }
            }
            if let Some(id) = target_id {
                if let Some((_, size)) = crate::drivers::loopdev::LOOP_DEVICE_MANAGER.get_info(id) {
                    if argp != 0 {
                        if write_user(&mm, argp as *mut u64, size as u64).is_err() {
                            return EFAULT.as_isize();
                        }
                        0
                    } else {
                        EFAULT.as_isize()
                    }
                } else {
                    EINVAL.as_isize()
                }
            } else {
                EINVAL.as_isize()
            }
        }
        LOOP_SET_STATUS64 | LOOP_SET_STATUS => 0,
        LOOP_SET_BLOCK_SIZE => {
            let bs = argp;
            if bs < 512 || bs > 4096 || bs.count_ones() != 1 {
                return EINVAL.as_isize();
            }
            0
        }
        LOOP_CONFIGURE => {
            let fd = {
                if let Ok(f) = read_user(&mm, argp as *const i32) {
                    f
                } else {
                    return EFAULT.as_isize();
                }
            };
            let bs = {
                if let Ok(b) = read_user(&mm, (argp + 4) as *const u32) {
                    b as usize
                } else {
                    return EFAULT.as_isize();
                }
            };
            if fd < 0 {
                return EBADF.as_isize();
            }
            if bs > 0 && (bs < 512 || bs > 4096 || bs.count_ones() != 1) {
                return EINVAL.as_isize();
            }
            0
        }
        0x5402 | 0x5403 | 0x5404 => {
            /* TCSETS / TCSETSW / TCSETSF */
            if !is_tty {
                warn!("[kernel] sys_ioctl: TCSETS request on non-tty fd {}", fd);
                return ENOTTY.as_isize();
            }
            if argp == 0 {
                return EFAULT.as_isize();
            }
            if let Ok(t) = read_user(&mm, argp as *const Termios) {
                crate::console::set_termios(crate::console::ConsoleTermios {
                    c_iflag: t.c_iflag,
                    c_oflag: t.c_oflag,
                    c_cflag: t.c_cflag,
                    c_lflag: t.c_lflag,
                    c_line: t.c_line,
                    c_cc: t.c_cc,
                });
                0
            } else {
                EFAULT.as_isize()
            }
        }
        SIOCGIFFLAGS => {
            // 获取网卡运行状态
            if let Ok(mut ifr) = read_user::<IfReq>(&mm, argp as *const IfReq) {
                // 网卡处于 UP (1) 且 RUNNING (0x40) 状态
                let flags: u16 = 0x1 | 0x40;
                ifr.ifru_data[0..2].copy_from_slice(&flags.to_ne_bytes());
                if write_user(&mm, argp as *mut IfReq, ifr).is_err() {
                    return EFAULT.as_isize();
                }
                0
            } else {
                EFAULT.as_isize()
            }
        }
        SIOCGIFADDR => {
            // 获取网卡当前的 IP
            if let Ok(mut ifr) = read_user::<IfReq>(&mm, argp as *const IfReq) {
                let iface = crate::net::NET_IFACE.exclusive_access();
                if let Some(ip) = iface.ip_addrs().first() {
                    let smoltcp::wire::IpAddress::Ipv4(ipv4) = ip.address();
                    ifr.ifru_data[0..2].copy_from_slice(&2u16.to_ne_bytes()); // AF_INET 协议族
                    ifr.ifru_data[2..4].copy_from_slice(&0u16.to_ne_bytes()); // 端口设为 0
                    ifr.ifru_data[4..8].copy_from_slice(&ipv4.0); // 真实的 IPv4 地址
                    if write_user(&mm, argp as *mut IfReq, ifr).is_err() {
                        return EFAULT.as_isize();
                    }
                }
                0
            } else {
                EFAULT.as_isize()
            }
        }
        SIOCGIFTXQLEN => {
            if let Ok(mut ifr) = read_user::<IfReq>(&mm, argp as *const IfReq) {
                let qlen: i32 = 1000;
                // 将 1000 写入 union 的前 4 个字节
                ifr.ifru_data[0..4].copy_from_slice(&qlen.to_ne_bytes());
                if write_user(&mm, argp as *mut IfReq, ifr).is_ok() {
                    0
                } else {
                    EFAULT.as_isize()
                }
            } else {
                EFAULT.as_isize()
            }
        }
        SIOCSIFADDR => {
            // 给 eth0 绑定新 IP！
            if let Ok(ifr) = read_user::<IfReq>(&mm, argp as *const IfReq) {
                // 从 ifreq.sockaddr_in 中提取 IPv4 字节流
                let ip_bytes = &ifr.ifru_data[4..8];
                let ip = smoltcp::wire::Ipv4Address::new(
                    ip_bytes[0],
                    ip_bytes[1],
                    ip_bytes[2],
                    ip_bytes[3],
                );
                let cidr = smoltcp::wire::IpCidr::new(smoltcp::wire::IpAddress::Ipv4(ip), 24); // 默认 24 位掩码
                let mut push_failed = false;
                //  将新 IP塞入协议栈！
                let mut iface = crate::net::NET_IFACE.exclusive_access();
                iface.update_ip_addrs(|addrs| {
                    // 如果这个 IP 还没绑过，就动态加进去
                    if !addrs.iter().any(|a| *a == cidr) {
                        if let Err(_) = addrs.push(cidr) {
                            push_failed = true; // 记录失败了
                        }
                    }
                });
                if push_failed {
                    warn!("[kernel]  动态添加网卡 IP 失败：IP 池已满！");
                    return ENOBUFS.as_isize();
                }
                info!("[kernel]  动态添加网卡 IP: {}", ip);
                0
            } else {
                EFAULT.as_isize()
            }
        }
        SIOCGIFINDEX => {
            if let Ok(mut ifr) = read_user::<IfReq>(&mm, argp as *const IfReq) {
                // 在标准的 struct ifreq 中，ifr_ifindex 和 ifr_hwaddr 属于同一个 union
                // 占用 ifru_data 的前 4 个字节（是一个 i32 类型的整数）
                let ifindex: i32 = 1; // 网卡 eth0 的 index 是 1
                ifr.ifru_data[0..4].copy_from_slice(&ifindex.to_ne_bytes());

                if write_user(&mm, argp as *mut IfReq, ifr).is_ok() {
                    0 // 成功返回
                } else {
                    EFAULT.as_isize()
                }
            } else {
                EFAULT.as_isize()
            }
        }

        0x8900..=0x89ff => {
            // 兜底：对其他未实现的 ifconfig / ip 命令配置请求返回 0
            Errno::ENOSYS.as_isize()
        }
        _ => {
            // 委托给文件自己的 ioctl（如 userfaultfd）
            file.ioctl(request as u32, argp, &mm)
                .map_or_else(|err| err.as_isize(), |n| n as isize)
        }
    }
}

#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy)]
pub struct Termios {
    pub c_iflag: u32,
    pub c_oflag: u32,
    pub c_cflag: u32,
    pub c_lflag: u32,
    pub c_line: u8,
    pub c_cc: [u8; 19], // 控制字符数组
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, Clone, Copy)]
pub struct Winsize {
    pub ws_row: u16,    // 行数
    pub ws_col: u16,    // 列数
    pub ws_xpixel: u16, // 像素宽度 (通常不用，填 0)
    pub ws_ypixel: u16, // 像素高度 (通常不用，填 0)
}

const TCGETS: u32 = 0x5401;
const TIOCGPGRP: u32 = 0x540F; // 获取前台进程组 ID
const TIOCSPGRP: u32 = 0x5410; // 设置前台进程组 ID
const TIOCGWINSZ: u32 = 0x5413;
const FIONBIO: u32 = 0x5421;
const RTC_RD_TIME: u32 = 0x80247009; // 真实的 RTC 读取指令号
const TIOCSCTTY: u32 = 0x540E; // 设置控制终端
                               //  网络接口相关命令 (Socket IOCTL)
pub const SIOCGIFFLAGS: u32 = 0x8913; // 获取网卡运行状态标志
pub const SIOCGIFADDR: u32 = 0x8915; // 获取网卡当前的 IP 地址
pub const SIOCSIFADDR: u32 = 0x8916; // 设置网卡当前的 IP 地址
pub const SIOC_NET_START: u32 = 0x8900;
pub const SIOC_NET_END: u32 = 0x89FF;
pub const SIOCGIFINDEX: u32 = 0x8933;
pub const SIOCGIFTXQLEN: u32 = 0x8942;
// Loop 设备相关的 ioctl 命令
const LOOP_SET_FD: u32 = 0x4C00; //设置 Loop 设备的后端文件描述符
const LOOP_CLR_FD: u32 = 0x4C01; //清除 Loop 设备的后端文件描述符
const LOOP_SET_STATUS64: u32 = 0x4C04; //设置 Loop 设备的状态（使用 LoopInfo64 结构体）
const LOOP_GET_STATUS64: u32 = 0x4C05; //获取 Loop 设备的状态（使用 LoopInfo64 结构体）
const LOOP_SET_STATUS: u32 = 0x4C02; //设置 Loop 设备的状态
const LOOP_CTL_GET_FREE: u32 = 0x4C82; //获取一个空闲的 Loop 设备编号
const LOOP_SET_BLOCK_SIZE: u32 = 0x4C09;
const LOOP_CONFIGURE: u32 = 0x4C0A;

const BLKGETSIZE64: u32 = 0x80081272; // BLKGETSIZE64

#[derive(zerocopy::IntoBytes, zerocopy::Immutable)]
#[repr(C)]
struct LoopInfo64 {
    lo_device: u64,
    lo_inode: u64,
    lo_rdevice: u64,
    lo_offset: u64,
    lo_sizelimit: u64,
    lo_number: u32,
    lo_encrypt_type: u32,
    lo_encrypt_key_size: u32,
    lo_flags: u32,
    lo_file_name: [u8; 64],
    lo_crypt_name: [u8; 64],
    lo_encrypt_key: [u8; 32],
    lo_init: [u64; 2],
}
#[repr(C)]
#[derive(zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::FromBytes, Clone, Copy, Default)]
pub struct IfReq {
    // 网卡名称
    pub ifr_name: [u8; 16],
    // 联合体数据 (包含了 sockaddr_in 或 flags 等)
    pub ifru_data: [u8; 24],
}

use crate::console::{set_tty_foreground_pgrp, tty_foreground_pgrp};
