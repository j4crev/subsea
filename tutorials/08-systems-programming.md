# Lesson 8: Systems Programming Features

This lesson covers the features that make Subsea useful below normal application code: raw syscalls, raw assembly, static data blocks, dispatch tables, virtual memory, and freestanding builds.

## Raw Linux Syscalls

Subsea provides helpers such as `linux.print`, `linux.read`, and `linux.exit`, but you can use raw syscall registers when needed:

```ss
main: {
  rax = 60
  rdi = 0
  linux.syscall
}
```

On x86-64 Linux, `rax` holds the syscall number and return value. Raw `syscall` has `rcx` and `r11` register effects by instruction contract. Subsea does not preserve syscall argument registers for raw syscalls.

## Reserving Virtual Memory

`linux.reserve(size)` asks Linux for readable/writable anonymous virtual memory. `linux.release(ptr, size)` returns it:

```ss
main: {
  rax = linux.reserve(4096)
  jmp .error if rax i< 0

  [rax] = "Hi\n"
  stack message:str = slice(rax, 3)
  linux.print message

  rbx = rax
  linux.release(rbx, 4096)
  jmp .error if rax i< 0

  linux.exit 0

.error:
  linux.exit 1
}
```

This is virtual memory, not a heap allocator. Keep track of the pointer and size you reserve.

## Static Data Blocks

Use `data` blocks for exact object-file metadata layout:

```ss
data request section ".requests" align 8 export keep {
  u64 0xc7b1dd30df4c8b88
  u64 0x0a82e883a194f07b
  u64 0
  u64 0
  addr response
  zero 16

response:
  u64 0
}

main: {
  linux.exit 0
}
```

Data blocks support fixed-width integer scalars, `addr <symbol>`, `zero <bytes>`, and labels inside the block. They are useful for boot protocols, firmware tables, linker-collected registries, and freestanding metadata.

## Raw Assembly

``asm `...` `` emits raw assembly for the selected target. The compiler treats the block as opaque text and passes it to the target assembler.

```ss
main: {
.hang:
  asm `hlt`
  jmp .hang
}
```

Port I/O is also possible in freestanding x86 code:

```ss
main: {
  al = 72
  asm `out 0xe9, al`

.hang:
  asm `hlt`
  jmp .hang
}
```

Raw assembly keeps hardware boundaries explicit. Prefer normal Subsea syntax when the compiler already supports the operation you need.

## Dispatch Tables

Pointer-sized memory can store function addresses:

```ss
mem handlers:ptr = [addr state_zero, addr state_one]

main: {
  rax = 1
  jmp handlers[rax * 8]:ptr
}

state_zero: {
  linux.exit 0
}

state_one: {
  linux.exit 1
}
```

Indirect jumps and calls use the same low-level model as assembly. Make sure stack depth is balanced at indirect jump sites.

## Freestanding Builds

The stable target is `x86` for x86-64 Linux userland. Experimental freestanding targets exist for code that does not use Linux process startup or helpers.

Build a freestanding object:

```sh
subsea build -t x86-free -o kernel.o kernel.ss
```

Link with a linker script:

```sh
subsea build -t x86-free -T kernel.ld -o kernel.elf kernel.ss
```

Build raw binary output through ELF plus `objcopy`:

```sh
subsea build -t x86-free -T kernel.ld --format binary -o kernel.bin kernel.ss
```

Freestanding raw binaries are experimental and are not bootable by themselves. See `examples/freestanding/` and `examples/limine/` for complete flows.

## Exercises

1. Rewrite `linux.exit 0` as a raw syscall.
2. Reserve one page, write a string into it, print the string, then release the page.
3. Build the halt-loop program for `x86-free` and inspect the emitted assembly.
