# syscall · 用户 ABI 与子系统适配

[模块索引](README.md) · [源码入口](../../os/src/syscall/mod.rs) · [调用实例](#调用实例)

[架构层](arch.md) 从异常寄存器取出调用号和六个参数，统一调用 `syscall(syscall_id: usize, args: [usize; 6]) -> isize`。分派入口位于 [mod.rs](../../os/src/syscall/mod.rs)。新增接口时在本层解释用户 ABI，资源状态变更交给相应子系统。

## 新增或修改入口

1. 在分派表核对编号、参数次序、符号扩展和返回类型。未匹配的编号走 `ENOSYS` 分支。按职责进入 `fs`、`mm`、`process`、`signal`、`sched`、`time`、`poll`、`net`、`ipc`、`cred`、`prctl`、`bpf` 或 `system`。
2. 用 [mm](mm.md) 读写用户内存。路径操作优先使用 [fs/path](../../os/src/syscall/fs/path.rs) 的 `read_path`、`path_base`、`lookup_at`、`parent_at`。`read_path` 将地址无效与长度超限分别转换为 `EFAULT` 和 `ENAMETOOLONG`。
3. 获取任务资源，在锁内保存必要的对象引用及标志，释放锁再执行可能阻塞的操作。子系统返回 `Result<T, Errno>` 时，在边界调用 [as_isize](errno.md) 转换错误。对已经返回 `isize` 的接口保留原返回值。

## 架构差异与重启

| 架构 | 调用号 | 六个参数 | 返回寄存器 | [clone](../../os/src/syscall/process/clone.rs) 的第 4、5 个参数 |
| --- | --- | --- | --- | --- |
| RISC-V | `x[17]` | `x[10]` 到 `x[15]` | `x[10]` | `tls, ctid` |
| LoongArch | `r[11]` | `r[4]` 到 `r[9]` | `r[4]` | `ctid, tls` |

两端在分派前把返回地址推进 4 字节。`exec` 可能替换上下文，返回后重新取 `current_trap_cx()`。内部返回 `ERESTART` 时回退 4 字节以重新执行调用，其他结果写入返回寄存器。

**验证**　针对新增路径分别覆盖成功、无效参数、跨页用户缓冲区及信号中断。涉及寄存器次序、结构体布局或重启时在两个架构上核对返回值。

## 调用实例

### RISC-V 传入调用号与六个参数

参数数组按 ABI 顺序构造，具体类型在分派时解释。见 [`arch/riscv/trap/mod.rs`](../../os/src/arch/riscv/trap/mod.rs#L94-L97)。

```rust
let result = syscall(
    cx.x[17],
    [cx.x[10], cx.x[11], cx.x[12], cx.x[13], cx.x[14], cx.x[15]],
);
```

### LoongArch 重新取得上下文并处理重启

前文已从 r[11] 取得调用号。重启分支保留原参数，普通返回分支更新 r[4]。见 [`arch/la/trap/mod.rs`](../../os/src/arch/la/trap/mod.rs#L370-L382)。

```rust
cx.set_rt(cx.get_rt() + 4);
// get system call return value
let result = syscall(
    syscall_id,
    [cx.r[4], cx.r[5], cx.r[6], cx.r[7], cx.r[8], cx.r[9]]
);
// cx is changed during sys_exec, so we have to call it again
cx = current_trap_cx();
if result == crate::syscall::errno::Errno::ERESTART.as_isize() {
    cx.set_rt(cx.get_rt() - 4);
} else {
    cx.r[4] = result as usize;
}
```
