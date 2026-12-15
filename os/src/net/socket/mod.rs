//! 各传输协议共享的轮询队列查询。
mod datagram;
mod raw;
mod stream;
mod unix;

pub use datagram::UdpSocket;
pub use raw::RawSocket;
pub use stream::TcpSocket;
pub use unix::{SocketFilter, UnixSocket, UnixSocketType};

use crate::errno::Errno;
use crate::errno::Errno::*;
use crate::fs::OpenFlags;
use crate::fs::{File, Stat}; // 引入 File trait 和 Stat
use crate::fs::{PollEvents, PollQueue};
use crate::mm::UserBuffer; // 引入 UserBuffer
use crate::net::vec;
use crate::net::SocketWaitQueue;
use crate::net::SOCKET_SET;
use crate::net::SOCKET_WAIT_QUEUES;
use crate::sync::MPSafeCell;
use crate::sync::WaitQueue;
use core::sync::atomic::AtomicBool;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use lazy_static::lazy_static;
use smoltcp::iface::SocketHandle;
use smoltcp::socket::raw::{
    PacketBuffer as RawPacketBuffer, PacketMetadata as RawPacketMetadata, Socket as RawSocketSmol,
};
use smoltcp::socket::tcp::State;
use smoltcp::socket::tcp::{Socket as TcpSocketSmol, SocketBuffer};
use smoltcp::socket::udp;
use smoltcp::wire::{IpAddress, IpEndpoint};
use smoltcp::wire::{IpProtocol, IpVersion};
use spin::Mutex;

use crate::process::check_pending_signal;
use crate::process::signal::get_pending_signals;
use crate::task::suspend_current_and_run_next;

fn socket_poll_wait_queue(
    handle: SocketHandle,
    writable: bool,
) -> Option<Arc<MPSafeCell<WaitQueue>>> {
    let queues = SOCKET_WAIT_QUEUES.lock();
    queues.get(&handle).map(|waiters| {
        if writable {
            waiters.tx_queue.clone()
        } else {
            waiters.rx_queue.clone()
        }
    })
}
