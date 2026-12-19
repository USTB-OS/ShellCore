# Compiler-generated dependencies include local headers and Rust include! files.
.DELETE_ON_ERROR:
$(OUT): $(SRC) single.mk build.py $(if $(filter musl,$(LIBC)),$(CC))
ifeq ($(suffix $(SRC)),.c)
	$(CC) -O2 -Wall -Wextra -pthread $(if $(filter static,$(TEST_LINK)),-static) -MMD -MP -MF $(OUT).d -o $@ $<
else
	rustc --edition=2021 --target $(TRIPLE) $(TEST_RUSTFLAGS) \
		-C opt-level=2 --emit=link,dep-info=$(OUT).d -o $@ $<
endif

-include $(OUT).d
