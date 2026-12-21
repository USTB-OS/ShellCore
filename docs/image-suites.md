# QEMU 回归与镜像测试

从仓库根目录运行。需要仓库指定的 Rust 工具链、Python 3、对应架构的 QEMU 和解压后的 raw 镜像。各个目标都会构建所需的用户程序和 virt 内核。QEMU 使用快照，每个脚本单独启动一次，测试写入不会保留在原始镜像上。

## 内核回归

```sh
make regression-rv
make regression-la
```

这两个目标使用内置的 `initproc_mmtest` 和镜像文件系统。运行器检查块缓存写回重试、Unix 套接字、System V IPC 和最终的 `MM_CLONE_REGRESSION pass` 标记。中途超时、QEMU 提前退出或缺少标记都会让目标失败。

## 镜像脚本

```sh
make list-suites-rv RV_IMAGE=/path/to/rv.img
make list-suites-la LA_IMAGE=/path/to/la.img
make suites-rv RV_IMAGE=/path/to/rv.img
make suites-la LA_IMAGE=/path/to/la.img SUITES=basic,busybox SUITE_LIBC=musl
make suites-rv RV_IMAGE=/path/to/rv.img SUITES=all SUITE_TIMEOUT=1800
```

运行 `make download-images` 准备镜像。默认读取 `images/sdcard-rv.img` 和 `images/sdcard-la.img`，兼容仓库根目录的旧路径。运行器先在客机内枚举 `/musl` 和 `/glibc` 的 `*_testcode.sh`，进入脚本所在目录后用 `sh` 执行。

| 变量 | 默认值 | 含义 |
| --- | --- | --- |
| `SUITES` | `standard` | 旧版 12 套测试。也可填 `all` 运行镜像内全部脚本，或用逗号分隔指定名称 |
| `SUITE_LIBC` | `both` | 运行发现的全部版本，也可指定 `musl` 或 `glibc` |
| `SUITE_TIMEOUT` | `600` | 单个脚本或内核回归的超时秒数，另有 60 秒等待 shell |
| `SUITE_MEM` | `2G` | QEMU 内存 |
| `SUITE_SMP` | `2` | QEMU 虚拟 CPU 数 |

`standard` 包含 basic、busybox、lua、libctest、libcbench、cyclictest、iperf、netperf、iozone、lmbench、unixbench、ltp。默认按名称检查，至少有一个 libc 版本就会执行。指定的测试缺失会显示 `MISSING` 并导致目标失败。两种 libc 的同名脚本分别计数。

串口日志在 `target/image-suites/<rv或la>/`。脚本最后的 `echo` 可能掩盖用例失败。运行器会检查退出码，并识别部分明确的失败文本，包括 `fopen failed`、`copy_file_range probing call: -1`、`testcase ... reject` 和 Expected 与 got 数值不一致。没有识别到错误时仍需结合套件日志或官方评分器判断子用例结果。
