# Compiler-generated dependencies include local headers and Rust include! files.
.DELETE_ON_ERROR:
$(OUT): $(SRC) single.mk build.py
ifeq ($(suffix $(SRC)),.c)
	$(CC) -O2 -Wall -Wextra -pthread -static -MMD -MP -MF $(OUT).d -o $@ $<
else
	rustc --edition=2021 --target $(TRIPLE) -C linker=$(CC) -C target-feature=+crt-static \
		-C opt-level=2 --emit=link,dep-info=$(OUT).d -o $@ $<
endif

-include $(OUT).d
