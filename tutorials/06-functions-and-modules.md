# Lesson 6: Functions And Modules

Functions are top-level code blocks. You pass values in registers, choose where results are written, and use `call` and `ret` explicitly.

## Calling A Function

```ss
main: {
  rdi = 2
  rsi = 3
  call add

  linux.print "sum = {u64}\n", rax
  linux.exit 0
}

add: {
  rax = rdi + rsi
  ret
}
```

There is no hidden argument-passing syntax. The caller and callee agree which registers hold inputs and outputs.

`main` cannot `ret`; ordinary called functions usually end with `ret`.

## Preservation Rules

Functions use a mixed caller/callee preservation convention:

- Caller-preserved registers: `rax`, `rcx`, `rdx`, `rdi`, `rsi`, and `r8` through `r11`.
- Callee-preserved registers: `rbx`, `rbp`, and `r12` through `r15`.

If a caller needs a caller-preserved register after a call, it should save it. If a callee changes a callee-preserved register, it must restore it before returning.

```ss
main: {
  rax = 99
  push rax

  rdi = 10
  rsi = 20
  call add
  rbx = rax

  pop rax

  linux.print "saved = {u64}\n", rax
  linux.print "sum = {u64}\n", rbx
  linux.exit 0
}

add: {
  rax = rdi + rsi
  ret
}
```

`push` and `pop` are pointer-width stack operations. Use them when you need explicit save/restore behavior around a call:

```ss
main: {
  rax = 42
  push rax

  call clobber_rax

  pop rax
  linux.print "restored = {u64}\n", rax
  linux.exit 0
}

clobber_rax: {
  rax = 0
  ret
}
```

Manual stack operations must be balanced. Every reachable `ret` and local label path must have a consistent stack depth.

## Function Contracts

Contracts document a physical register interface:

```ss
main: {
  rdi = 40
  rsi = 2
  call add
  linux.print "sum = {u64}\n", rax
  linux.exit 0
}

add: (rdi:u64, rsi:u64) -> rax:u64 {
  rax = rdi + rsi
  ret
}
```

Contracts do not change call syntax. They make the register interface explicit and let the compiler check contracted functions conservatively. The bracketed portion is an effects list; today each effect is a register that may be clobbered. Contracted functions cannot contain opaque calls, inline assembly, syscalls, or runtime helpers.

## Indirect Calls

Calls can target a register or memory operand containing a function address:

```ss
buf callback:ptr = addr handler

main: {
  rax = [callback]
  call rax
  linux.exit 0
}

handler: {
  linux.print "called through a pointer\n"
  ret
}
```

Indirect call targets must be 64-bit integer registers or memory operands.

## Imports And Exports

Reusable functions and static declarations can be imported from another `.ss` file. Imports are explicit and relative to the importing file.

Create `lib/debug.ss`:

```ss
export write_message: {
  linux.print "from imported code\n"
  ret
}
```

Create `main.ss` next to `lib/`:

```ss
import write_message from "lib/debug.ss"

main: {
  call write_message
  linux.exit 0
}
```

Only exported symbols can be imported. Private helpers and storage can still be used inside the imported file.

Top-level memory and data can also be exported:

```ss
export buf lookup:u8 = [10, 20, 30]
```

Then import it:

```ss
import lookup from "lib/tables.ss"
```

Function-local `const` bindings are not importable.

## Exercises

1. Write `max2` that takes `rdi` and `rsi`, returns the larger unsigned value in `rax`, and call it from `main`.
2. Use `push` and `pop` around a `call` to preserve a caller-owned register.
3. Add a function contract to `max2`.
4. Move `max2` into `lib/math.ss`, export it, import it from `main.ss`, and run the program.
