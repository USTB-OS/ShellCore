# 用户态测试程序构建与运行

在仓库根目录运行。每个架构有独立的 ext4 测试盘，ShellCore 和 Linux 挂载同一路径，执行同一份 Linux ABI ELF。默认使用静态 glibc，支持 glibc 和 musl 分别进行静态或动态链接。

需要 Python 3.11+、GNU Make、binutils 的 readelf、对应架构的交叉 GCC 和静态 glibc。Rust 使用仓库指定的工具链，首次使用时安装 Linux 目标。

```sh
rustup target add riscv64gc-unknown-linux-gnu loongarch64-unknown-linux-gnu
make test-list
make test-build-rv
make test-build-la
make test-build-rv CASE=syscall
make test-build-la CASE=fs/file_io
```

例如，最后一条命令生成 `tests/build/la/fs/file_io`。test-build 只编译并校验 ELF。两种架构的输出互相独立。

## 选择 libc 和链接方式

```sh
rustup target add riscv64gc-unknown-linux-musl loongarch64-unknown-linux-musl
make test-build-rv LIBC=musl LINK=static CASE=syscall/getpid
make test-both-la LIBC=musl LINK=static CASE=fs/file_io
make test-build-rv LIBC=musl LINK=dynamic CASE=syscall/getpid
make test-build-la LIBC=glibc CASE=fs/file_io
make test-both-rv LIBC=musl CASE=fs/file_io
```

所有 test-build、test-image、test-run、test-linux 和 test-both 目标都接受 `LIBC` 和 `LINK`。不传参数或传 `LIBC=static` 等价于 `LIBC=glibc LINK=static`，沿用原路径。静态 musl 使用 `LIBC=musl LINK=static`，产物保存在 `tests/build/musl-static/<rv或la>/`。单独传 `LIBC=musl` 或 `LIBC=glibc` 时默认 `LINK=dynamic`。动态模式的产物、镜像和日志位于 `tests/build/<musl或glibc>/<rv或la>/`。打包时按 PT_INTERP 和 DT_NEEDED 递归收集目标库。musl 使用本地编译的 1.2.5 运行库，glibc 使用目标 GCC 的库。首次安装、离线准备和 ELF 检查见 [开发手册](../docs/开发手册.md#选择链接方式)。

## 共享测试镜像

运行目标会自动构建镜像和所需内核。也可以只打包镜像。

```sh
make test-image-rv
make test-image-la
make test-run-rv CASE=syscall/getpid
make test-linux-rv CASE=syscall/getpid
make test-both-rv CASE=fs/file_io
make test-both-la CASE=fs/file_io
make test-both-rv CASE=benchmarks/waitbench TEST_ARGS="10"
```

| 目标后缀 | 测试盘 | 日志目录 |
| --- | --- | --- |
| rv | tests/build/rv/tests.img | tests/build/rv/logs/ |
| la | tests/build/la/tests.img | tests/build/la/logs/ |

- test-run 运行 ShellCore，test-linux 运行 Linux，test-both 依次执行两者。两种架构都支持这三个目标。每个程序在独立的 QEMU 快照中从根目录启动，路径为 `/tests/<用例名>`。运行写入在退出后丢弃。
- 镜像始终包含本架构全部可用测试。运行时 CASE 仅选择要执行的程序或目录，省略时执行全部，含耗时基准。TEST_ARGS 只适用于单个程序，可用引号分组，限可打印 ASCII。
- 可设置 SUITE_MEM、SUITE_SMP、SUITE_TIMEOUT，默认分别为 2G、2 和 600 秒。启动等待上限另计 60 秒。非零退出、超时或 QEMU 异常退出会让目标失败。串口日志按内核和用例名保存，同名覆盖。退出码不校验性能数值。
- 需要 e2fsprogs 的 mkfs.ext4 和 debugfs，无需 sudo 或挂载宿主机文件系统。默认只从 RV_IMAGE 或 LA_IMAGE 读取 /musl/busybox，也可用 TEST_BUSYBOX 指定对应架构的静态 BusyBox。运行阶段只挂载 tests.img。Linux 的 initramfs 由同一镜像提取 BusyBox 生成，用于挂载测试盘并切换根目录。
- 默认容量为 256 MiB，使用 TEST_IMAGE_MB 修改。镜像中的 /tests.manifest 记录架构、容量、打包脚本及程序的 SHA-256。输入未变时复用已有镜像。重建时只打包当前构建清单内的 ELF，成功后替换旧镜像。
- 运行需要对应架构的 QEMU。Linux 目标要求已初始化 linux 子模块，LoongArch Linux 还需要 LA_EFI 指向可用的 UEFI 固件。原有比赛镜像使用 suites-rv 和 suites-la 入口。

## 新增程序

- 在 `tests/cases/` 下放置带 main 的单文件 `.c` 或 `.rs`。例如 `cases/syscall/getpid.c` 的用例名为 `syscall/getpid`。目录和文件主名可用英文字母、数字、下划线和连字符。用例名必须唯一。
- 单文件 C 使用 GCC、-O2 和 -pthread。Rust 使用 2021 edition 和标准库。LIBC 选择运行库，LINK 选择链接方式。Make 根据编译器生成的依赖文件跟踪本地头文件和 Rust 引用文件。
- `CASE` 可以是完整用例名或所在目录，省略时选择全部。所有产物都检查 ELF64、目标架构、入口、解释器和动态库依赖。

## 导入已有源码

把可信的项目放到 `tests/external/<项目名>/`，使用 `CASE=external/<项目名>`。发现 Cargo.toml 或 Makefile 后，整个目录作为一个程序，内部源文件不会重复注册。两者同时存在时使用 Cargo。构建会执行项目的构建脚本。

- Cargo 项目需有一个与 package.name 同名的二进制，或通过 package.default-run 指定。Cargo 使用 release 配置和独立的目标目录。
- Make 项目需自包含，默认目标生成与目录同名的可执行文件，并使用传入的 CC 和 LDFLAGS。静态模式传入 -static，动态模式传入空的 LDFLAGS。musl 必须用 CC 指定的包装器来链接。请导入干净的源码。为隔离双架构的中间文件，每次都复制到临时目录构建。
- 独立源文件可直接复制或使用符号链接。

## 性能基准

在 [benchmarks/](benchmarks/README.md) 中添加独立程序即可自动发现。用例名保留 benchmarks/ 前缀，生成的 ELF 位于 tests/build/rv/benchmarks/ 或 tests/build/la/benchmarks/。

```sh
make test-list CASE=benchmarks
make test-build-rv CASE=benchmarks
make test-build-la CASE=benchmarks
make test-build-rv CASE=benchmarks/mmbench
```

test-list 显示支持的架构。dumpstats 和 timeprobe 使用 RISC-V 汇编，LoongArch 批量构建时会跳过这两项，单独指定时会报错。新加的架构限定程序可在 build.py 的 RV_ONLY 中登记。

user/ 仍管理内核启动所需的 initproc 和裸机运行库。普通构建跳过 mmbench 和 waitbench 专用入口，嵌入式构建会先生成对应的静态 ELF。
