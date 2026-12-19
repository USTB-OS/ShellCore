# 性能基准

从仓库根目录使用 [统一测试构建入口](../README.md) 编译。默认同时发现本目录和 cases 下的用户程序。

```sh
make test-build-rv CASE=benchmarks/mmbench
make test-build-la CASE=benchmarks/waitbench
```

## 共享镜像运行

```sh
make test-both-rv CASE=benchmarks/waitbench TEST_ARGS="10"
make test-both-la CASE=benchmarks/mmbench TEST_ARGS="50 2"
sh tests/benchmarks/run_waitbench.sh kernel 10
sh tests/benchmarks/run_waitbench.sh linux 10
```

两个旧脚本是 RISC-V 的快捷入口。kernel 和 linux 模式默认都从 tests/build/rv/tests.img 运行，使用仓库内核构建目标。无需 Alpine、HTTP 服务或串口传输 ELF。可通过 SMP 和 TIMEOUT 设置核心数与超时，mmbench 另支持 WORKERS。

## RISC-V 嵌入式运行

以下目标将静态 ELF 嵌入对应的 initproc，再编译专用内核，输出到 tests/build/rv/benchmarks/。两个目标共用内核构建目录，需串行执行。

```sh
make kernel-rv-mmbench
make kernel-rv-waitbench
EMBEDDED=1 sh tests/benchmarks/run_mmbench.sh kernel
EMBEDDED=1 sh tests/benchmarks/run_waitbench.sh kernel
```

显式指定 EMBEDDED=1 时仍挂载相同测试盘，但执行的是嵌入 initproc 的副本，仅支持默认参数。历史测量见 [RESULTS.md](RESULTS.md) 和本目录的 TSV 文件。部分历史内容由 LLM 生成，仅供参考。
