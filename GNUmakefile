# Nuke built-in rules.
.SUFFIXES:

override comma := ,

# Delete the target of a failed recipe.
.DELETE_ON_ERROR:

# Target architecture to build for.
ARCH := x86_64

# Cargo profile to build the kernel with.
PROFILE := dev

# User QEMU flags, appended to the QEMU command.
QEMUFLAGS := -m 2G

ifeq ($(ARCH),x86_64)
    override TARGET := x86_64-unknown-none
    override LIMINE_EFI := BOOTX64.EFI
    override QEMU_ARCHFLAGS := -M q35 -serial stdio -debugcon file:target/image/$(ARCH)/debugcon.log
else ifeq ($(ARCH),aarch64)
    override TARGET := aarch64-unknown-none-softfloat
    override LIMINE_EFI := BOOTAA64.EFI
    override QEMU_ARCHFLAGS := -M virt -cpu cortex-a72 -device ramfb -serial stdio
else ifeq ($(ARCH),riscv64)
    override TARGET := riscv64gc-unknown-none-elf
    override LIMINE_EFI := BOOTRISCV64.EFI
    override QEMU_ARCHFLAGS := -M virt -cpu rv64 -device ramfb -serial stdio
else
    $(error Architecture $(ARCH) not supported)
endif

# Whether QEMU uses KVM, by default if the host runs the target architecture
# and can use KVM.
KVM := $(if $(and $(filter $(ARCH),$(shell uname -m)),$(shell test -r /dev/kvm -a -w /dev/kvm && echo yes)),yes,no)

# With KVM, the host's CPU is passed through, so that the kernel sees its
# features. Features that prevent migrating the VM, like an invariant TSC,
# are only passed through on x86_64 with `migratable=no`.
ifeq ($(KVM),yes)
    override QEMU_ACCELFLAGS := -accel kvm -cpu host$(if $(filter x86_64,$(ARCH)),$(comma)migratable=no)
endif

# Cargo puts the dev profile into `debug`, all others into their own name.
override PROFILE_DIR := $(if $(filter dev,$(PROFILE)),debug,$(PROFILE))
override KERNEL := target/$(TARGET)/$(PROFILE_DIR)/kernel-limine
override IMAGE_DIR := target/image/$(ARCH)
override IMAGE := $(IMAGE_DIR)/kernel.iso

override OVMF := target/edk2-ovmf-bins/ovmf-code-$(ARCH).fd
override QEMU_FW := -drive if=pflash,unit=0,format=raw,file=$(OVMF),readonly=on

override QEMUFLAGS := $(QEMU_ARCHFLAGS) $(QEMU_ACCELFLAGS) -no-reboot $(QEMUFLAGS)

.PHONY: all
all: $(IMAGE)

.PHONY: run
run: $(OVMF) $(IMAGE)
	qemu-system-$(ARCH) -cdrom $(IMAGE) $(QEMU_FW) $(QEMUFLAGS)

ifeq ($(ARCH),x86_64)
.PHONY: run-bios
run-bios: $(IMAGE)
	qemu-system-$(ARCH) -cdrom $(IMAGE) -boot d $(QEMUFLAGS)
endif

.INTERMEDIATE: target/edk2-ovmf-bins.tar.gz
target/edk2-ovmf-bins.tar.gz:
	mkdir -p target
	curl -fL -o $@ https://github.com/osdev0/edk2-ovmf-stable-bins/releases/latest/download/edk2-ovmf-bins.tar.gz

target/edk2-ovmf-bins/ovmf-code-%.fd: target/edk2-ovmf-bins.tar.gz
	rm -rf target/edk2-ovmf-bins
	gunzip < $< | tar -xf - -C target
	touch $@

.INTERMEDIATE: target/limine-binary.tar.gz
target/limine-binary.tar.gz:
	mkdir -p target
	curl -fL -o $@ https://github.com/Limine-Bootloader/Limine/releases/latest/download/limine-binary.tar.gz

# Date the source by the tarball, so that the utility is rebuilt whenever
# the tarball is extracted again.
target/limine-binary/limine.c: target/limine-binary.tar.gz
	rm -rf target/limine-binary
	gunzip < $< | tar -xf - -C target
	touch -r $< $@

# The host utility, used for BIOS images.
target/limine-binary/limine: target/limine-binary/limine.c
	$(MAKE) -C target/limine-binary

.PHONY: kernel
kernel:
	cargo build -p kernel-limine --target $(TARGET) --profile $(PROFILE)

$(IMAGE): kernel boot/limine/limine.conf target/limine-binary/limine
	rm -rf $(IMAGE_DIR)/iso_root
	mkdir -p $(IMAGE_DIR)/iso_root/boot/limine $(IMAGE_DIR)/iso_root/EFI/BOOT
	cp $(KERNEL) $(IMAGE_DIR)/iso_root/boot/kernel
	cp boot/limine/limine.conf target/limine-binary/limine-uefi-cd.bin $(IMAGE_DIR)/iso_root/boot/limine/
ifeq ($(ARCH),x86_64)
	cp target/limine-binary/limine-bios.sys target/limine-binary/limine-bios-cd.bin $(IMAGE_DIR)/iso_root/boot/limine/
endif
	cp target/limine-binary/$(LIMINE_EFI) $(IMAGE_DIR)/iso_root/EFI/BOOT/
	xorriso -as mkisofs -R -r -J \
		$(if $(filter x86_64,$(ARCH)),-b boot/limine/limine-bios-cd.bin -no-emul-boot -boot-load-size 4 -boot-info-table) \
		-hfsplus -apm-block-size 2048 \
		--efi-boot boot/limine/limine-uefi-cd.bin \
		-efi-boot-part --efi-boot-image --protective-msdos-label \
		$(IMAGE_DIR)/iso_root -o $@
ifeq ($(ARCH),x86_64)
	target/limine-binary/limine bios-install $@
endif
	rm -rf $(IMAGE_DIR)/iso_root

.PHONY: clean
clean:
	rm -rf target/image

.PHONY: distclean
distclean: clean
	rm -rf target/limine-binary target/edk2-ovmf-bins
