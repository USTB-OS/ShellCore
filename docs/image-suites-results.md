# 镜像测试记录 · 2026-12-16

以 `4b8e0de` 为基线，在 QEMU virt、2 个虚拟 CPU、2 GiB 内存下，分别对 `sdcard-rv.img` 和 `sdcard-la.img` 运行 musl 与 glibc 脚本。每个套件独占一次 `-snapshot` 启动。原始镜像、镜像里的脚本和仓库运行器均无改动。下表汇总各轮内核修复后的复测结果，长套件保留各自最近一次的日志。

| 套件 | RV musl | RV glibc | LA musl | LA glibc | 统计口径 |
| --- | --- | --- | --- | --- | --- |
| Basic | 32 | 32 | 32 | 32 | 开始与结束标记配对，execve 以 END main 结束。挂载使用内存卷 |
| BusyBox | 53 | 53 | 53 | 53 | testcase success 条数，含 dmesg |
| Lua | 9 | 9 | 9 | 9 | testcase success 条数 |
| libctest | 217/217 | 178/217 | 217/217 | 179/217 | Pass! 条数与总数，静态和动态分别计数 |
| libcbench | 27 | 27 | 27 | 27 | 输出耗时的项目数 |
| cyclictest | 4/4 | 4/4 | 0/4 | 4/4 | 单线程、八线程各含有无压力两种情况 |
| iperf | 6/6 | 6/6 | 6/6 | 6/6 | 基础、并行、反向 TCP 和 UDP |
| netperf | 5/5 | 5/5 | 5/5 | 5/5 | 以各子项 end 标记计数 |
| IOzone | 8 | 8 | 8 | 8 | IOzone test complete 次数 |
| LMbench | 完成 | 完成 | 超时 | 超时 | LA 在 105 秒内只输出首个 Simple syscall 测量 |
| UnixBench | 分项复测 | 分项复测 | 分项复测 | 分项复测 | 全套跑到结束，24 项有计数。修复后单独复测其余三个 Shell 项 |
| LTP | 106 项返回 | 106 项返回 | 106 项返回 | 106 项返回 | 第 107 项 cgroup_fj_proc 超时，不能按返回数量计通过 |

## 验证范围

- 早期基线中 Basic、Lua 在没执行有效用例时也会返回 0。核对每项日志时同时检查用例标记、错误文本和组结束标记。性能套件只验证执行情况，未使用官方评分器。
- 两个架构的 `make regression-rv` 和 `make regression-la` 都通过。新增检查覆盖 getrlimit/setrlimit 与 prlimit64 共用状态、指针重叠、非法参数、共享内存中的 robust futex 持有者退出，以及两类 accept 错误。
- QEMU 串口记录保存在本地 `target/image-suites/{rv,la}/`，文件名为 `<libc>-<suite>.log`。UnixBench 的 `<libc>-unixbench.log` 保留修复前整套输出，`<libc>-unixbench-shell.log` 记录修复后分别用 1、8、16 并发执行 20 秒的结果。复现入口见 [镜像测试说明](image-suites.md)。

## 兼容范围和剩余问题

- 仅为 root 调用的、root 所有的 0644 普通文件放行指定启动路径。范围是 musl 和 glibc 目录下的 basic/run-all.sh、multi.sh、tst.sh，要求解释器为不带参数的 /bin/sh。镜像没有第二分区，Basic 的 /dev/vda2 挂载请求使用 tmpfs，限指定 mnt 目录。该测试覆盖目录切换与恢复，未验证 VFAT 和磁盘持久化。
- 镜像没有 UnixBench 的 sort.src。内核仅在缺失时提供 256 行内存排序输入。Shell 子项可验证执行，耗时不可与标准数据集直接比较。
- glibc libctest 有线程取消、缓冲 I/O 超时和字符串、区域设置等断言失败。不同轮次的线程用例结果有波动。LA musl cyclictest 报 unable to get scheduler parameters。资源限制支持查询和设置，部分资源尚未强制执行。robust futex 清理未实现优先级继承。
- LTP 启动脚本对所有退出码都打印 FAIL LTP CASE。本轮 106 个已返回项目中，四组分别有 15、16、16、16 个返回 0，各有 57 个返回 32。脚本按目录枚举所有文件，直接执行了 cgroup_fj_proc 辅助程序。未跳过、强制终止或伪造该程序的返回值，105 秒后由宿主结束该次 QEMU。
- 额外的 cagent 脚本使用 Bash 数组语法，镜像的 BusyBox sh 在第 7 行报语法错误。它不属于以上 12 套。
