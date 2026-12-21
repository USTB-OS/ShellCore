export RUSTUP_DIST_SERVER=https://mirrors.ustc.edu.cn/rust-static
export RUSTUP_UPDATE_ROOT=https://mirrors.ustc.edu.cn/rust-static/rustup

MODE ?= release
LOG ?= OFF
RV_SMP ?= 8
# Prefer managed disks and retain compatibility with root-level raw files.
image_path = $(or $(firstword $(wildcard images/sdcard-$(1).img sdcard-$(1).img)),images/sdcard-$(1).img)
RV_IMAGE ?= $(call image_path,rv)
LA_IMAGE ?= $(call image_path,la)
IMAGE_ARCH ?= both
RV_MEM ?= 16G
LA_SMP ?= 12
LA_MEM ?= 16G
RV_GDB_PORT ?= 1234
LA_GDB_PORT ?= 1235
# default, sh, ltp, uptime
INIT ?= default
# virt, visionfive2, 2k1000
BOARD ?= virt
RV_ELF ?= os/target/riscv64gc-unknown-none-elf/$(MODE)/os
LA_ELF ?= os/target/loongarch64-unknown-none/$(MODE)/os
TFTP_ROOT ?= /srv/tftp
SATA_IMAGE ?= $(LA_IMAGE)
SERIAL_PORT ?=
SERIAL_BAUD ?= 115200
BOARD_IP ?= 192.168.1.20
SERVER_IP ?=
TFTP_TIMEOUT ?= 900
SATA_WRITE_TIMEOUT ?= 900
SATA_VERIFY_TIMEOUT ?= 900

.PHONY: sata sata-verify build-user-la copy-user-la build-la copy-la debug-la

GDB_MUL_EXITS = $(shell command -v gdb-multiarch)

ifneq ($(GDB_MUL_EXITS),)
	GDB = gdb-multiarch
else
	GDB = gdb
endif

# 完整构建
all: prev build-user copy-user build copy
rv: prev-rv build-user-rv copy-user-rv build-rv copy-rv
la: prev-la build-user-la copy-user-la build-la copy-la

prev: prev-rv prev-la
prev-rv: 
	cd os && $(MAKE) env-la
prev-la: 
	cd os && $(MAKE) env-la

build: build-rv build-la
build-rv:
	cd os && $(MAKE) build MODE=$(MODE) LOG=$(LOG) INIT=$(INIT) BOARD=$(BOARD)
ifeq ($(BOARD),visionfive2)
	cd os && cp target/riscv64gc-unknown-none-elf/$(MODE)/os ../kernel-rv-$(BOARD)
	@echo "  -> Making binary for VisionFive2..."
	rust-objcopy -O binary kernel-rv-$(BOARD) kernel-rv-$(BOARD).bin
	sudo mkdir -p $(TFTP_ROOT) && sudo cp -f kernel-rv-$(BOARD).bin $(TFTP_ROOT)
	sudo ip link set enp3s0 up
	sudo ip addr replace 192.168.1.100/24 dev enp3s0
endif
build-la:
	cd os && $(MAKE) build-la MODE=$(MODE) LOG=$(LOG) INIT=$(INIT) BOARD=$(BOARD)
ifeq ($(BOARD),2k1000)
	@echo "  -> Packing uImage for 2K1000..."
	cd os && cp target/loongarch64-unknown-none/$(MODE)/os ../kernel-la-$(BOARD)
	python3 boot/build_uimage.py kernel-la-$(BOARD) kernel-la-$(BOARD).uImage
	@echo "  -> Making binary for 2K1000..."
	rust-objcopy -O binary kernel-la-2k1000 kernel-la-2k1000.bin
	mkdir -p ~/loongson/tftproot && cp -f kernel-la-2k1000.bin ~/loongson/tftproot
	mkdir -p ~/loongson/tftproot && cp -f kernel-la-2k1000.uImage ~/loongson/tftproot
endif

build-user: build-user-rv build-user-la
build-user-rv:
	cd user && $(MAKE) build ARCH=riscv64
build-user-la:
	cd user && $(MAKE) build ARCH=loongarch64

copy: copy-rv  copy-user-rv copy-la  copy-user-la
copy-rv:	
	cd os && cp target/riscv64gc-unknown-none-elf/$(MODE)/os ../kernel-rv
ifeq ($(BOARD),visionfive2)
	cd os && cp target/riscv64gc-unknown-none-elf/$(MODE)/os ../kernel-rv-$(BOARD)
	@echo "  -> Making binary for VisionFive2..."
	rust-objcopy -O binary kernel-rv-$(BOARD) kernel-rv-$(BOARD).bin
endif
copy-la:
	cd os && cp target/loongarch64-unknown-none/$(MODE)/os ../kernel-la
ifeq ($(BOARD),2k1000)
	cd os && cp target/loongarch64-unknown-none/$(MODE)/os ../kernel-la-$(BOARD)
	@echo "  -> Packing uImage for 2K1000..."
	python3 boot/build_uimage.py kernel-la-$(BOARD) kernel-la-$(BOARD).uImage
	@echo "  -> Making binary for 2K1000..."
	rust-objcopy -O binary kernel-la-2k1000 kernel-la-2k1000.bin
endif

copy-user: copy-user-rv copy-user-la
copy-user-rv:
	cd user && find target/riscv64gc-unknown-none-elf/release/ -maxdepth 1 -name 'initproc*' ! -name '*.*' -exec cp -f {} ../os/src/arch/riscv/ \;
copy-user-la:
	cd user && find target/loongarch64-unknown-none/release/ -maxdepth 1 -name 'initproc*' ! -name '*.*' -exec cp -f {} ../os/src/arch/la/ \;

test-rv: MODE = release
test-rv: build-user-rv copy-user-rv build-rv copy-rv
	@rm -f kernel_output.log
	@qemu-system-riscv64 -machine virt \
	-kernel kernel-rv \
	-m 16G -nographic -smp $(RV_SMP) \
	-snapshot \
	-bios default -drive file=$(RV_IMAGE),if=none,format=raw,id=x0 \
	-device virtio-blk-device,drive=x0,bus=virtio-mmio-bus.0 \
	-no-reboot \
	-device virtio-net-device,netdev=net0 \
	-netdev user,id=net0,hostfwd=udp::6200-:2000,hostfwd=tcp::6200-:2000 \
	-rtc base=utc \
	| tee kernel_output.log

test-la: MODE = release
test-la: build-user-la copy-user-la build-la copy-la
	@rm -f kernel_output.log
	@qemu-system-loongarch64 \
	-kernel kernel-la \
	-m $(LA_MEM) -nographic \
	-smp $(LA_SMP) \
	-drive file=$(LA_IMAGE),if=none,format=raw,id=x0 \
	-device virtio-blk-pci,drive=x0 \
	-snapshot \
	-no-reboot \
	-device virtio-net-pci,netdev=net0 \
	-netdev user,id=net0 \
	-rtc base=utc \
	| tee kernel_output.log

test-la-2k1000: MODE = release
test-la-2k1000: BOARD = 2k1000
test-la-2k1000: build-user-la copy-user-la build-la copy-la
	@rm -f kernel_output.log
	@qemu-system-loongarch64 \
	-machine virt \
	-cpu la464 \
	-kernel kernel-la-2k1000 \
	-m 16G -nographic \
	-smp $(LA_SMP) \
	-snapshot \
	-drive file=$(LA_IMAGE),if=none,format=raw,id=x0 \
	-device virtio-blk-pci,drive=x0 \
	-no-reboot \
	-device virtio-net-pci,netdev=net0 \
	-netdev user,id=net0 \
	-rtc base=utc \
	| tee kernel_output.log

debug-rv: MODE = debug
debug-rv: build-user-rv copy-user-rv build-rv copy-rv
	@rm -f kernel_output.log
	@qemu-system-riscv64 -machine virt \
	-kernel kernel-rv \
	-m $(RV_MEM) -nographic -smp $(RV_SMP) \
	-bios default -drive file=$(RV_IMAGE),if=none,format=raw,id=x0 \
	-device virtio-blk-device,drive=x0,bus=virtio-mmio-bus.0 \
	-snapshot \
	-no-reboot \
	-device virtio-net-device,netdev=net \
	-netdev user,id=net \
	-rtc base=utc \
	-semihosting-config enable=on,target=native \
	-S -gdb tcp::$(RV_GDB_PORT) \
	-monitor tcp::1236,server,nowait \
	| tee kernel_output.log

debug-la: MODE = debug
debug-la: build-user-la copy-user-la build-la copy-la
	@rm -f kernel_output.log
	@qemu-system-loongarch64 \
	-machine virt \
	-kernel kernel-la \
	-m $(LA_MEM) -nographic \
	-smp $(LA_SMP) \
	-snapshot -drive file=$(LA_IMAGE),if=none,format=raw,id=x0 \
	-device virtio-blk-pci,drive=x0 \
	-no-reboot \
	-device virtio-net-pci,netdev=net0 \
	-netdev user,id=net0 \
	-rtc base=utc \
	-S -gdb tcp::$(LA_GDB_PORT) \
	-monitor tcp::1237,server,nowait \
	| tee kernel_output.log

gdb-rv: MODE = debug
gdb-rv:
	@$(GDB) $(RV_ELF) \
	-ex "set confirm off" \
	-ex "set pagination off" \
	-ex "set print thread-events off" \
	-ex "set scheduler-locking off" \
	-ex "set schedule-multiple on" \
	-ex "target extended-remote :$(RV_GDB_PORT)" \
	-ex "info threads" \

#	-ex "b os::syscall::process::sys_exec"
	
#	-ex "b os::syscall::fs::sys_dup2"
    
gdb-la: MODE = debug
gdb-la:
	@$(GDB) $(LA_ELF) \
	-ex "set confirm off" \
	-ex "set pagination off" \
	-ex "set print thread-events off" \
	-ex "set schedule-multiple off" \
	-ex "set scheduler-locking on" \
	-ex "set tdesc filename tools/la-gdb/loongarch64-fpu-lsx-lasx-lbt.xml" \
	-ex "target remote :$(LA_GDB_PORT)" \
	-ex "info threads"

# Split the raw LoongArch disk image for U-Boot TFTP, then overwrite SATA LBA 0.
# SERIAL_PORT is deliberately required so an unintended serial adapter is not used.
sata:
	@test -n "$(SERIAL_PORT)" || { echo "SERIAL_PORT is required, e.g. make sata SERIAL_PORT=/dev/ttyUSB0"; exit 2; }
	@test -f "$(SATA_IMAGE)" || { echo "missing SATA_IMAGE: $(SATA_IMAGE)"; exit 2; }
	mkdir -p "$(TFTP_ROOT)"
	rm -f "$(TFTP_ROOT)/$(notdir $(SATA_IMAGE)).part-"*
	split -b 1G -d -a 3 "$(SATA_IMAGE)" "$(TFTP_ROOT)/$(notdir $(SATA_IMAGE)).part-"
	python3 toolkits/2k1000-board-formmater/auto-formmat.py \
		--serial "$(SERIAL_PORT)" --baud "$(SERIAL_BAUD)" \
		--board-ip "$(BOARD_IP)" $(if $(SERVER_IP),--server-ip "$(SERVER_IP)") \
		--tftp-root "$(TFTP_ROOT)" --image-name "$(notdir $(SATA_IMAGE))" \
		--tftp-timeout "$(TFTP_TIMEOUT)" --write-timeout "$(SATA_WRITE_TIMEOUT)" \
		--verify-timeout "$(SATA_VERIFY_TIMEOUT)" --yes

# Verify existing SATA contents against the already generated TFTP image parts.
# This target only reads SATA; it never runs `scsi write`.
sata-verify:
	@test -n "$(SERIAL_PORT)" || { echo "SERIAL_PORT is required, e.g. make sata-verify SERIAL_PORT=/dev/ttyUSB0"; exit 2; }
	python3 toolkits/2k1000-board-formmater/auto-formmat.py \
		--serial "$(SERIAL_PORT)" --baud "$(SERIAL_BAUD)" \
		--tftp-root "$(TFTP_ROOT)" --image-name "$(notdir $(SATA_IMAGE))" \
		--verify-timeout "$(SATA_VERIFY_TIMEOUT)" --verify-only

# Discover and run OS competition suites in isolated QEMU snapshots.
SUITES ?= standard
SUITE_TIMEOUT ?= 600
SUITE_LIBC ?= both
SUITE_MEM ?= 2G
SUITE_SMP ?= 2
SUITE_INIT = sh

.PHONY: suites-rv suites-la list-suites-rv list-suites-la suite-kernel-rv suite-kernel-la
suite-kernel-rv:
ifneq ($(filter mmbench waitbench,$(SUITE_INIT)),)
	$(MAKE) test-build-rv CASE=benchmarks/$(SUITE_INIT) LIBC=static LINK=static
endif
	cd user && cargo build $(if $(filter mmbench waitbench,$(SUITE_INIT)),--features $(SUITE_INIT)) --release --target riscv64gc-unknown-none-elf --bin initproc_$(SUITE_INIT)
	cp user/target/riscv64gc-unknown-none-elf/release/initproc_$(SUITE_INIT) os/src/arch/riscv/
	$(MAKE) -C os kernel BOARD=virt MODE=release LOG=OFF INIT=$(SUITE_INIT)

suite-kernel-la:
	cd user && RUSTFLAGS="-Clink-arg=-Tsrc/linker-la.ld -Ctarget-feature=-ual" cargo build --release --target loongarch64-unknown-none -Z build-std=core,alloc,compiler_builtins -Z build-std-features="" --bin initproc_$(SUITE_INIT)
	cp user/target/loongarch64-unknown-none/release/initproc_$(SUITE_INIT) os/src/arch/la/
	$(MAKE) -C os kernel-la BOARD=virt MODE=release LOG=OFF INIT=$(SUITE_INIT)

suites-rv list-suites-rv: suite-kernel-rv
suites-la list-suites-la: suite-kernel-la
suites-rv list-suites-rv suites-la list-suites-la:
	python3 scripts/image_suites.py $(if $(filter %-rv,$@),rv "$(RV_IMAGE)",la "$(LA_IMAGE)") \
		--suites "$(SUITES)" --libc "$(SUITE_LIBC)" --timeout "$(SUITE_TIMEOUT)" \
		--mem "$(SUITE_MEM)" --smp "$(SUITE_SMP)" $(if $(filter list-%,$@),--list)

.PHONY: regression-rv regression-la
regression-rv regression-la:
	$(MAKE) suite-kernel-$(lastword $(subst -, ,$@)) SUITE_INIT=mmtest
	python3 scripts/image_suites.py $(if $(filter %-rv,$@),rv "$(RV_IMAGE)",la "$(LA_IMAGE)") \
		--regression --timeout "$(SUITE_TIMEOUT)" --mem "$(SUITE_MEM)" --smp "$(SUITE_SMP)"

# Linux reference kernels, kept separate from the competition build.
LINUX_JOBS ?= $(shell nproc)
LINUX_MEM ?= $(SUITE_MEM)
LINUX_SMP ?= $(SUITE_SMP)
LA_EFI ?= /usr/share/qemu-efi-loongarch64/QEMU_EFI.fd
linux_out = $(CURDIR)/build/linux/$(linux_platform)
linux_make = $(MAKE) -C linux O=$(linux_out) ARCH=$(linux_arch) CROSS_COMPILE=$(linux_prefix)-linux-gnu-

.PHONY: linux-rv linux-la run-linux-rv run-linux-la
linux-rv: linux_platform = rv
linux-rv: linux_arch = riscv
linux-rv: linux_prefix = riscv64
linux-rv: linux_target = Image
linux-la: linux_platform = la
linux-la: linux_arch = loongarch
linux-la: linux_prefix = loongarch64
linux-la: linux_target = vmlinux.efi
linux-rv linux-la:
	@test -f linux/Makefile || { echo 'Run git submodule update --init --depth 1 linux'; exit 1; }
	$(linux_make) KCONFIG_ALLCONFIG=$(CURDIR)/configs/linux/virt.config alldefconfig
	$(linux_make) -j$(LINUX_JOBS) $(linux_target)

linux_qemu = -machine virt -m $(LINUX_MEM) -smp $(LINUX_SMP) -nographic -nic none \
	-no-reboot -snapshot -drive file="$(linux_disk)",if=none,format=raw,id=x0 \
	-initrd build/linux/$(linux_platform)/initramfs.cpio -append "console=ttyS0,115200"

run-linux-rv: linux_platform = rv
run-linux-rv: linux_disk = $(RV_IMAGE)
run-linux-rv: linux-rv
	sh scripts/linux-initramfs.sh build/linux/rv "$(RV_IMAGE)"
	qemu-system-riscv64 $(linux_qemu) -bios default \
		-kernel build/linux/rv/arch/riscv/boot/Image \
		-device virtio-blk-device,drive=x0,bus=virtio-mmio-bus.0

run-linux-la: linux_platform = la
run-linux-la: linux_disk = $(LA_IMAGE)
run-linux-la: linux-la
	sh scripts/linux-initramfs.sh build/linux/la "$(LA_IMAGE)"
	qemu-system-loongarch64 $(linux_qemu) -bios "$(LA_EFI)" \
		-kernel build/linux/la/arch/loongarch/boot/vmlinux.efi \
		-device virtio-blk-pci,drive=x0

LIBC ?= static
export LIBC
test_link = $(or $(LINK),$(if $(filter static,$(LIBC)),static,dynamic))
test_variant = $(if $(filter static,$(test_link)),$(if $(filter musl,$(LIBC)),musl-static/),$(LIBC)/)
test_base = tests/build/$(test_variant)$(test_arch)

# Standalone Linux ABI test programs. No kernel or disk image required.
.PHONY: test-list test-build-rv test-build-la
test-list test-build-rv test-build-la: export TEST_CASE := $(CASE)
test-list test-build-rv test-build-la:
	@python3 tests/build.py $(patsubst test-build-%,%,$@)

include tests/benchmarks/embedded.mk

# One test disk per architecture, shared by both kernels.
TEST_IMAGE_MB ?= 256
.PHONY: test-image-rv test-image-la
export TEST_BUSYBOX
test-image-rv test-image-la:
	@python3 tests/image.py $(if $(filter test-image-rv,$@),rv "$(RV_IMAGE)",la "$(LA_IMAGE)") --size "$(TEST_IMAGE_MB)"

test-program-targets := test-run-rv test-run-la test-linux-rv test-linux-la test-both-rv test-both-la
.PHONY: $(test-program-targets) test-initrd-rv test-initrd-la
test-run-rv test-both-rv: suite-kernel-rv test-image-rv
test-run-la test-both-la: suite-kernel-la test-image-la
test-linux-rv test-both-rv: test-initrd-rv
test-linux-la test-both-la: test-initrd-la

test-initrd-rv: linux-rv test-image-rv
test-initrd-la: linux-la test-image-la
test-initrd-rv test-initrd-la: test_arch = $(lastword $(subst -, ,$@))
test-initrd-rv test-initrd-la:
	sh scripts/linux-initramfs.sh build/linux/$(test_arch) $(test_base)/tests.img $(test_base)/initramfs.cpio

$(test-program-targets): test_arch = $(lastword $(subst -, ,$@))
$(test-program-targets): test_mode = $(word 2,$(subst -, ,$@))
$(test-program-targets):
	python3 scripts/run_tests.py $(test_arch) $(test_mode) --base "$(test_base)" --la-efi "$(LA_EFI)" \
		--timeout "$(SUITE_TIMEOUT)" --mem "$(SUITE_MEM)" --smp "$(SUITE_SMP)"

.PHONY: ci-test ci-list
ci-test ci-list:
	@RV_IMAGE="$(RV_IMAGE)" LA_IMAGE="$(LA_IMAGE)" python3 scripts/ci_suites.py \
		$(if $(filter ci-list,$@),--list) $(if $(CI_ARCH),--arch "$(CI_ARCH)") \
		$(if $(CI_LIBC),--libc "$(CI_LIBC)") --timeout "$(SUITE_TIMEOUT)" \
		--mem "$(SUITE_MEM)" --smp "$(SUITE_SMP)"

.PHONY: download-images verify-images release-images
download-images verify-images:
	@RV_IMAGE="$(RV_IMAGE)" LA_IMAGE="$(LA_IMAGE)" sh images/download.sh $(patsubst %-images,%,$@) "$(IMAGE_ARCH)"

release-images:
	@sh images/download.sh release both
