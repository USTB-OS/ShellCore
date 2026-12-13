mod accept;
mod bind;
mod connect;
mod getpeername;
mod getsockname;
mod getsockopt;
mod listen;
mod recvfrom;
mod recvmsg;
mod sendmsg;
mod sendto;
mod setsockopt;
mod shutdown;
mod socket;
mod socketpair;

pub use accept::sys_accept;
pub use bind::sys_bind;
pub use connect::sys_connect;
pub use getpeername::sys_getpeername;
pub use getsockname::sys_getsockname;
pub use getsockopt::sys_getsockopt;
pub use listen::sys_listen;
pub use recvfrom::sys_recvfrom;
pub use recvmsg::sys_recvmsg;
pub use sendmsg::sys_sendmsg;
pub use sendto::sys_sendto;
pub use setsockopt::sys_setsockopt;
pub use shutdown::sys_shutdown;
pub use socket::sys_socket;
pub use socketpair::sys_socketpair;

use crate::task::current_task;
use crate::net::socket::{TcpSocket, UnixSocket, UnixSocketType};
use crate::process::*;
use crate::process::signal::get_pending_signals;
use crate::syscall::Errno::*;
use crate::syscall::Arc;
use crate::mm::{try_translated_read, try_translated_write, translated_byte_buffer, UserBuffer};
use crate::syscall::errno::Errno;
use alloc::vec;
use crate::net::MsgHdr;
use crate::net::IoVec;
use crate::net::netlink::StandardNetlinkSocket;
use crate::net::socket::UdpSocket;
use crate::process::FileDescriptor;
use crate::process::FdFlags;
use crate::net::net_poll;
use core::sync::atomic::{AtomicU16, Ordering};
use crate::fs::{OpenFlags, create_fifo_in_dentry};
use crate::timer::TimeVal;
use crate::get_time_ms;
use smoltcp::socket::tcp::State;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SockAddrIn {
    pub sin_family: u16, // AF_INET = 2
    pub sin_port: u16,   // 端口，需使用 .to_be() 转换大端序
    pub sin_addr: u32,   // IPv4地址，需转换大端序
    pub sin_zero: [u8; 8],
}

//端口分配器 POSIX 标准的临时端口范围通常是 49152 ~ 65535
static NEXT_EPHEMERAL_PORT: AtomicU16 = AtomicU16::new(49152);
static NEXT_IPV4_ID: AtomicU16 = AtomicU16::new(1);

fn ipv4_header_checksum(header: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut chunks = header.chunks_exact(2);
    for chunk in &mut chunks {
        sum = sum.wrapping_add(u16::from_be_bytes([chunk[0], chunk[1]]) as u32);
    }
    if let Some(&byte) = chunks.remainder().first() {
        sum = sum.wrapping_add((byte as u32) << 8);
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn wrap_raw_payload_in_ipv4(
    payload: &[u8],
    protocol: u8,
    destination: [u8; 4],
) -> Option<alloc::vec::Vec<u8>> {
    let total_len = 20usize.checked_add(payload.len())?;
    if total_len > u16::MAX as usize {
        return None;
    }
    let source = if destination[0] == 127 {
        [127, 0, 0, 1]
    } else {
        let iface = crate::net::NET_IFACE.exclusive_access();
        iface.ip_addrs().iter().find_map(|cidr| {
            let smoltcp::wire::IpAddress::Ipv4(address) = cidr.address();
            Some(address.0)
        })?
    };
    let mut packet = vec![0u8; total_len];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
    packet[4..6].copy_from_slice(&NEXT_IPV4_ID.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    packet[8] = 64;
    packet[9] = protocol;
    packet[12..16].copy_from_slice(&source);
    packet[16..20].copy_from_slice(&destination);
    let checksum = ipv4_header_checksum(&packet[..20]);
    packet[10..12].copy_from_slice(&checksum.to_be_bytes());
    packet[20..].copy_from_slice(payload);
    Some(packet)
}

fn alloc_ephemeral_port() -> u16 {
    let mut port = NEXT_EPHEMERAL_PORT.fetch_add(1, Ordering::Relaxed);
    if  port < 49152 {
        NEXT_EPHEMERAL_PORT.store(49152, Ordering::Relaxed);
        port = 49152;
    }
    port
}

const O_RDWR: u32 = 0o2;
const ACCEPT_HEARTBEAT_INTERVAL_MS: usize = 5_000;//证明不死锁的调试

// Linux 标准的网络套接字常量定义
const SOL_SOCKET: i32 = 1;  // 配置层级：通用套接字层
const SO_SNDBUF: i32 = 7;  // 选项名称：发送缓冲区大小
const SO_RCVBUF: i32 = 8;  // 选项名称：接收缓冲区大小
