# Legacy RISC-V runners embed a single static test ELF in initproc.
.PHONY: kernel-rv-mmbench kernel-rv-waitbench
kernel-rv-mmbench kernel-rv-waitbench: bench = $(patsubst kernel-rv-%,%,$@)
kernel-rv-mmbench kernel-rv-waitbench:
	$(MAKE) suite-kernel-rv SUITE_INIT=$(bench)
	cp os/target/riscv64gc-unknown-none-elf/release/os tests/build/rv/benchmarks/$@
