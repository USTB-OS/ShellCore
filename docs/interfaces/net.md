# net · 协议栈轮询与套接字

[模块索引](README.md) · [源码入口](../../os/src/net/mod.rs) · [调用实例](#调用实例)

常规读写和就绪检查经 [File](fs.md) 分派。需要绑定、建立连接、指定目的地址或构造本地套接字对时，使用 [socket](../../os/src/net/socket/mod.rs) 导出的具体类型。以太网帧由 [drivers](drivers.md) 收发。

## 协议接口

| 对象 | 入口和调用约定 |
| --- | --- |
| [TcpSocket](../../os/src/net/socket/stream.rs) | `listen(port) -> Result<(), Errno>` 建立监听，`add_backlog_listener` 补充监听句柄。`pending_connection()` 返回状态和可选的句柄、端口、远端信息，`from_accepted_handle` 包装已接受的句柄 |
| TCP 主动连接 | `connect(IpEndpoint) -> isize` 发起连接。发起成功后需继续轮询并检查 `state()`。当前 [connect 调用方](../../os/src/syscall/net/connect.rs) 以 `Established` 判断成功，`Closed` 时返回 `ECONNREFUSED` |
| [UdpSocket](../../os/src/net/socket/datagram.rs) | `bind(port)`、`connect(endpoint)`、`sendto(buf, endpoint)` 返回 `isize`。`peer()` 查询对端，`disconnect()` 清除关联。`recvfrom(&mut buf)` 返回 `Option<(usize, IpEndpoint)>`，区分无报文与零长度报文 |
| [UnixSocket](../../os/src/net/socket/unix.rs) | `pair(UnixSocketType) -> (Self, Self)` 建立相连端点。`attach_filter` 持有 `Arc<dyn SocketFilter>` |
| [RawSocket](../../os/src/net/socket/raw.rs)、[StandardNetlinkSocket](../../os/src/net/netlink.rs) | 分别以 `u8`、`i32` 协议号构造。前者提供 `try_recv_packet`，后者通过文件读写处理 Netlink 消息 |

## 轮询与锁顺序

`net_poll()` 每轮先处理回环再处理网卡，二者均无活动时提前结束，一次至多 32 轮。随后检查套接字状态、唤醒等待者并清理失效句柄。

同时访问接口和套接字时保持接口锁在前、`SOCKET_SET` 在后。调用 `net_poll()` 前释放这些锁和等待队列索引锁，以免重入。[启动代码](../../os/src/process/init.rs) 只在非 `default` 配置下创建专用网络工作线程，调试时还需检查调用路径自身的轮询点。

**验证**　运行 `socket_regression` 与 `poll_regression`，检查本地对端关闭、非阻塞读和并发连接。吞吐回归再对照 iperf 与 netperf。

## 调用实例

### 把本地套接字对装入文件表

调用方已预留两个 fd。为每端分别设置描述符标志和打开状态，随后释放表锁。见 [`syscall/net/socketpair.rs`](../../os/src/syscall/net/socketpair.rs#L41-L46)。

```rust
let (left, right) = UnixSocket::pair(socket_kind);
let status = O_RDWR as usize | if (socket_type & SOCK_NONBLOCK) != 0 { SOCK_NONBLOCK } else { 0 };
let fd_flags = FdFlags::from_bits_truncate(socket_type);
inner.set_fd(left_fd, Arc::new(left), fd_flags, status);
inner.set_fd(right_fd, Arc::new(right), fd_flags, status);
drop(inner);
```

### 在工作线程中推进协议栈

每次轮询后休眠 100 毫秒，传入调度接口的单位为微秒。见 [`process/task/worker.rs`](../../os/src/process/task/worker.rs#L128-L135)。

```rust
pub fn net_kernel_worker() -> ! {
    const NET_POLL_INTERVAL_US: usize = 100_000;

    loop {
        crate::net::net_poll();
        sleep_current_for_us(NET_POLL_INTERVAL_US);
    }
}
```
