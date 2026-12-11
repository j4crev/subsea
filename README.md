# Subsea

Subsea is a machine-oriented language with readable syntax and direct access to registers, memory, and operating-system interfaces.

## Install

Stable `x86` builds require GNU `as` and `ld` at runtime.

```sh
version=0.4.0
asset="subsea-${version}-x86_64-linux.tar.gz"
base="https://github.com/j4crev/subsea/releases/download/v${version}"
curl -fLO "$base/$asset"
curl -fLO "$base/$asset.sha256"
sha256sum --check "$asset.sha256"
tar -xzf "$asset"
sudo install -m 0755 subsea /usr/local/bin/subsea
subsea --version
```

`objcopy` is needed only for experimental freestanding `--format binary` output. See [Getting Started](docs/getting-started.md) for package-manager examples and setup details.

## Quickstart

Create `hello.ss`:

```ss
main: {
  linux.print "Hello from Subsea!\n"
  linux.exit 0
}
```

Build and run it:

```sh
subsea run hello.ss
```

Every program defines `main`. Because it is the process entry rather than a called function, `main` cannot `ret`; it must exit or otherwise transfer control without returning.

## Status

| Target | Release status |
| --- | --- |
| `x86` | Stable: x86-64 Linux userland |
| `x86-free` | Experimental: x86-64 freestanding |
| `aarch` | Experimental: AArch64 Linux userland |
| `aarch-free` | Experimental: AArch64 freestanding |

Known limitations include:
- runtime floating-point printing
- freestanding raw binaries that are not bootable by themselves
- targets that may change or have incomplete toolchain/runtime coverage

## Why subsea?

Subsea is for programmers who want assembly-level control without writing every program as raw assembly, and who want machine access that C does not provide as ordinary language features.

- **More readable than assembly:** use structured functions, readable assignment syntax, named constants, layouts, imports, and formatted Linux helpers while still controlling registers and memory directly.
- **Physical registers are first-class:** write `rax = 10`, pass values in `rdi` or `x0`, use register pairs such as `rdx:rax`, and call through registers or memory without leaving the language.
- **Compiler-checked register contracts:** document function inputs, outputs, and register effects; Subsea checks target register names, widths, alias overlap, output coverage, callee effects, callee-saved writes, and stack alignment.
- **Direct hardware and OS interfaces:** issue raw Linux syscalls, use port I/O and inline assembly where needed, build freestanding objects, link with custom scripts, or emit raw binaries for low-level environments.
- **Explicit machine semantics:** choose signed or unsigned operations at the instruction level, control integer widths, use explicit memory access sizes, and avoid C's abstract object model when you need raw address-based programming.
- **Object and archive workflows:** build relocatable objects or static archives, declare external register-level interfaces with `extern`, and link Subsea code with other low-level objects.

## Documentation

- [Getting Started](docs/getting-started.md)
- [Tutorials](tutorials/README.md)
- [Examples](docs/examples.md), including [Subsea vs x86-64 assembly](examples/subsea-vs-x86/README.md)
