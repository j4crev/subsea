# Targets And Toolchains

Release stability and implementation completion are separate. A feature may be implemented and tested on an experimental backend without making that target stable for v0.1.

| Target | Output environment | v0.1 status |
| --- | --- | --- |
| `x86` | x86-64 Linux userland | Stable, default |
| `x86-free` | x86-64 freestanding | Experimental |
| `aarch` | AArch64 Linux userland | Experimental |
| `aarch-free` | AArch64 freestanding | Experimental |

## Stable x86

The supported host/target combination is x86-64 Linux compiling `x86`. The prebuilt compiler is a static musl binary; users need only `subsea` plus GNU `as` and `ld`. Linux helpers such as `linux.print`, `linux.read`, `linux.reserve`, `linux.release`, and `linux.exit` are available.

Linux builds and runs may include repeatable `--link-input <path>` options for target-compatible relocatable objects or static archives. `subsea build --format object` writes a relocatable object instead of linking; `subsea build --format archive` writes a static archive containing the generated object. These unlinked formats do not require `main`. Subsea invokes the target linker directly for linked Linux builds; it does not add libc startup files, shared-library setup, `-l`/`-L` discovery, or a compiler-driver link step.

## AArch64 Linux

Select experimental AArch64 Linux output with `--target aarch` or `-t aarch`. Building requires an appropriate AArch64 GNU assembler and linker. Cross-running can use an explicit runner:

```sh
subsea emit-asm -t aarch main.ss
subsea build -t aarch main.ss
subsea run -t aarch --runner qemu-aarch64 main.ss
```

AArch64 Linux accepts the same `--link-input` option as `x86`, but inputs must match the AArch64 target.

## Freestanding

`x86-free` and `aarch-free` reject Linux helpers because a freestanding environment does not provide Linux process services. A build produces an object unless a linker script is supplied:

```sh
subsea build -t x86-free -o kernel.o kernel.ss
subsea build -t x86-free -T kernel.ld -o kernel.elf kernel.ss
subsea build -t aarch-free -o kernel.o kernel.ss
subsea build -t aarch-free -T kernel.ld -o kernel.elf kernel.ss
```

Linker-script builds pass the target linker emulation, such as `elf_x86_64` or `aarch64elf`. Use `--linker` to select a cross-linker or `ld.lld`. Repeat `--link-input` to add target-compatible objects or archives to the link; object and archive builds do not run a linker.

Raw binary output is experimental and requires `objcopy`:

```sh
subsea build -t x86-free -T kernel.ld --format binary -o kernel.bin kernel.ss
```

A raw binary is not bootable by itself. It still needs the appropriate boot sector, firmware header, boot protocol metadata, or bootloader. See the [freestanding](../examples/freestanding/README.md) and [Limine](../examples/limine/README.md) examples.
