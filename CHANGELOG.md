# Changelog

All notable user-visible changes to Subsea are documented here.

## [0.4.0] - 2026-08-30

### Breaking

- Renamed top-level `mem` declarations to `buf`; use `buf name:type...` for static writable storage.

### Changed

- Refactored tutorials so static memory and pointers are introduced before stack string descriptors and input, with manual `push` / `pop` covered alongside function preservation rules.

## [0.3.0] - 2026-08-27

### Added

- Linux `build` and `run` accept repeatable `--link-input` paths for linker objects and archives.
- Linux and freestanding `build` accept `--format object` and `--format archive` to produce unlinked relocatable artifacts without requiring `main`.
- Function contracts are retained through lowering and validated against the selected target's register set and widths.
- Function contracts now require outputs on every returning path, compose direct calls to contracted callees, and conservatively reject callee-saved register writes.
- `extern` functions can declare linker-provided functions or define globally visible functions for object/archive linking.
- Function contract bracket lists are now documented as effects lists; current effects are register clobbers.

## [0.2.0] - 2026-08-25

### Breaking

- Use "asm `...`" (command surrounded by backticks) to inline raw Assembly, instead of `asm.<arch> ""`

### Added

- Multiline raw Assembly.

### Fixed

- Better Assembly emission for some arithmetic.
- Better error helpers when register widening is needed.

## [0.1.0] - 2026-08-21

First public release.

### Added

- Stable x86-64 Linux compilation through the `x86` target.
- A prebuilt static musl x86-64 Linux compiler binary.
- Register, memory, integer, scalar floating-point, control-flow, function, import, stack, layout, static-data, and Linux runtime features described in the language reference.
- Assembly emission with optional source annotations.
- Experimental `x86-free`, `aarch`, and `aarch-free` targets.
- Experimental freestanding object, linker-script ELF, and raw binary output.

### Known Limitations

- Runtime floating-point printing is not supported.
- Raw freestanding binaries are not bootable without platform-specific boot support.
- Experimental targets do not carry the stable target's compatibility commitment.

[0.4.0]: https://github.com/j4crev/subsea/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/j4crev/subsea/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/j4crev/subsea/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/j4crev/subsea/releases/tag/v0.1.0
