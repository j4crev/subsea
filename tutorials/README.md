# Subsea Tutorials

These lessons teach Subsea progressively, starting from a runnable Linux program and ending with the low-level features that make Subsea useful as an assembly alternative.

Subsea is intentionally low-level. You work with real CPU registers, explicit memory widths, labels, syscalls, and target-specific details, but you get readable assignment syntax, checked widths, formatted printing, frame-backed variables, imports, layouts, and other compiler help.

## Lessons

1. [First Program](01-first-program.md) - run a program, print text, and exit correctly.
2. [Registers And Arithmetic](02-registers-and-arithmetic.md) - assign registers, use constants, widths, arithmetic, bitwise operators, and conversions.
3. [Control Flow](03-control-flow.md) - use local labels, conditional jumps, comparisons, loops, and guard clauses.
4. [Memory And Pointers](04-memory-and-pointers.md) - declare static memory, load/store through memory, use addresses, strings, slices, and layouts.
5. [Stack And Input](05-stack-and-input.md) - use function-local storage, stack strings, stack buffers, and `linux.read`.
6. [Functions And Modules](06-functions-and-modules.md) - call functions, return values in registers, respect preservation rules, document contracts, and import exports.
7. [Floating Point And Intrinsics](07-floating-point-and-intrinsics.md) - use XMM registers, floating memory, casts, comparisons, and typed intrinsics.
8. [Systems Programming Features](08-systems-programming.md) - use raw syscalls, raw assembly, static data blocks, freestanding builds, and dispatch tables.

## How To Run Examples

From the repository root, put a lesson example in a `.ss` file and run it with:

```sh
subsea run lesson.ss
```

If you are developing Subsea from this checkout instead of using an installed compiler, use:

```sh
cargo run -- run lesson.ss
```

For assembly output:

```sh
subsea emit-asm --annotate lesson.ss
```

## Prerequisites

The stable path is x86-64 Linux targeting `x86`. Normal Linux programs require GNU `as` and `ld`, usually from your distribution's `binutils` package.

See also:

- [Getting Started](../docs/getting-started.md)
- [Language Reference](../docs/language-reference.md)
- [CLI Reference](../docs/cli.md)
- [Examples](../docs/examples.md)
