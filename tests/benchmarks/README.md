# 性能基准

从仓库根目录使用 [统一测试构建入口](../README.md) 编译。默认同时发现本目录和 cases 下的用户程序。

```sh
make test-build-rv CASE=benchmarks/mmbench
make test-build-la CASE=benchmarks/waitbench
```

## RISC-V 嵌入式运行

以下目标将静态 ELF 嵌入对应的 initproc，再编译专用内核，输出到 tests/build/rv/benchmarks/。两个目标共用内核构建目录，需串行执行。

```sh
make kernel-rv-mmbench
make kernel-rv-waitbench
EMBEDDED=1 sh tests/benchmarks/run_mmbench.sh kernel
EMBEDDED=1 sh tests/benchmarks/run_waitbench.sh kernel
```

原有运行脚本仅支持 RISC-V，Linux 模式仍需准备 alpine_linux/Image 和 alpine_linux/initramfs-lts。历史测量见 [RESULTS.md](RESULTS.md) 和本目录的 TSV 文件。部分历史内容由 LLM 生成，仅供参考。
