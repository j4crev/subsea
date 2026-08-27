# CLI Reference

Use `subsea help`, `subsea help run`, `subsea help build`, or `subsea help emit-asm` for the installed version's authoritative usage.

## Commands

```sh
subsea run main.ss
subsea build main.ss
subsea emit-asm main.ss
subsea emit-asm --annotate main.ss
```

- `run` compiles, links, and executes a Linux program. It exits with the program's exit code.
- `build` writes an executable for Linux targets unless `--format object` or `--format archive` is used. For freestanding targets it writes an object by default, or a linked ELF when given `-T`.
- `emit-asm` writes target assembly to stdout. `--annotate` adds source locations, source statements, imported-source locations, and generated-region comments.

Intermediate assembly and objects use unique directories under `target/subsea/build-*`. The default Linux executable is `target/subsea/main`; the default object output is `target/subsea/main.o`; the default archive output is `target/subsea/main.a`.

## Run Options

`run` accepts only `x86` and `aarch`. It runs directly unless `--runner <program>` is supplied. Repeat `--link-input <path>` to add target-compatible object or archive files to the link. Program arguments must follow `--`:

```sh
subsea run -t aarch --runner qemu-aarch64 main.ss -- argument-one --flag
subsea run --link-input helper.o main.ss
```

## Build Options

```text
-t, --target <TARGET>       Select x86, x86-free, aarch, or aarch-free
-o <PATH>                   Set the output path
    --timings               Print phase timings
    --entry <SYMBOL>        Set the freestanding linker-visible entry symbol
-T, --linker-script <PATH>  Link a freestanding object with a linker script
    --link-input <PATH>     Add an object or archive to the link; repeatable
    --format <FORMAT>       Select elf (default), object, archive, or binary
    --linker <PROGRAM>      Select the freestanding linker
```

Linux targets reject freestanding-only options except `--link-input`. Linux link inputs do not require a linker script. Freestanding `--link-input` and `--format binary` require `-T`. `--format object` assembles only, and `--format archive` assembles then archives the generated object. Neither can be combined with link-only options. Binary output links an ELF and then invokes `objcopy -O binary`.

Use object or archive output for modules that provide bodyful `extern` functions, and pass those files to a later linked build with `--link-input` to satisfy declaration-only `extern` calls. Unlinked object and archive builds parse the source as a library, so `main` is not required.

Link inputs are passed to the target linker after Subsea's generated object and in command-line order. Subsea supports relocatable objects and static archives as path inputs; malformed files, wrong-architecture objects, duplicate symbols, archive ordering issues, and unresolved symbols are reported by the linker.

```sh
subsea build -o my_util main.ss
subsea build --format object -o main.o main.ss
subsea build --format archive -o libmain.a main.ss
subsea build --link-input helper.o -o my_util main.ss
subsea build -t x86-free -o kernel.o kernel.ss
subsea build -t x86-free -T kernel.ld -o kernel.elf kernel.ss
subsea build -t x86-free -T kernel.ld --format binary -o kernel.bin kernel.ss
subsea build -t x86-free --linker ld.lld -T kernel.ld -o kernel.elf kernel.ss
subsea build -t x86-free -T kernel.ld --link-input boot.o --link-input tables.o -o kernel.elf kernel.ss
subsea build --timings main.ss
```

For freestanding builds, `--entry` changes the linker-visible symbol emitted for source-level `main`; the source function remains named `main`.

See [Targets and Toolchains](targets.md) for target status and external tools.
