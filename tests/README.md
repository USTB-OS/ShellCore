# 用户态测试程序构建

在仓库根目录运行。此阶段只构建 Linux ABI 静态 ELF，不启动 QEMU，不修改磁盘镜像。

需要 Python 3.11+、GNU Make、binutils 的 readelf、对应架构的交叉 GCC 和静态 glibc。Rust 使用仓库指定的工具链，首次使用时安装 Linux 目标。

```sh
rustup target add riscv64gc-unknown-linux-gnu loongarch64-unknown-linux-gnu
make test-list
make test-build-rv
make test-build-la
make test-build-rv CASE=syscall
make test-build-la CASE=fs/file_io
```

例如，最后一条命令生成 `tests/build/la/fs/file_io`。运行器尚未接入，编译成功只表示产物通过 ELF 检查。两种架构的输出互相独立。

## 新增程序

- 在 `tests/cases/` 下放置带 main 的单文件 `.c` 或 `.rs`。例如 `cases/syscall/getpid.c` 的用例名为 `syscall/getpid`。目录和文件主名可用英文字母、数字、下划线和连字符。用例名必须唯一。
- 单文件 C 使用 GCC、-O2、-pthread 和 -static。Rust 使用 2021 edition、标准库和静态 CRT。Make 根据编译器生成的依赖文件跟踪本地头文件和 Rust 引用文件。
- `CASE` 可以是完整用例名或所在目录，省略时选择全部。所有产物都检查 ELF64、目标架构、入口、解释器和动态库依赖。

## 导入已有源码

把可信的项目放到 `tests/external/<项目名>/`，使用 `CASE=external/<项目名>`。发现 Cargo.toml 或 Makefile 后，整个目录作为一个程序，内部源文件不会重复注册。两者同时存在时使用 Cargo。构建会执行项目的构建脚本。

- Cargo 项目需有一个与 package.name 同名的二进制，或通过 package.default-run 指定。Cargo 使用 release 配置和独立的目标目录。
- Make 项目需自包含，默认目标生成与目录同名的可执行文件，并接受 CC、CROSS_COMPILE 和 LDFLAGS=-static。请导入干净的源码。为隔离双架构的中间文件，每次都复制到临时目录构建。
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
