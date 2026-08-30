# Lesson 5: Stack And Input

Use function-level `let` and `buf` declarations for frame-backed storage and fixed-size local buffers. Use `linux.read` to read bytes from stdin into writable memory.

## Scalar Stack Variables

Function-level `let` and `buf` declarations live in the current function's stack frame:

```ss
main: {
  let mut count:u64 = 0

.loop:
  jmp .done if count u>= 5
  linux.print "count = {}\n", count
  count = count + 1
  jmp .loop

.done:
  linux.exit 0
}
```

Scalar `let` declarations require an explicit width and initializer. Using a frame-backed binding as an operand loads from its slot. Assigning to it requires `let mut` and stores into its slot.

If a function uses frame-backed declarations, Subsea reserves `rbp` for the stack frame in that function. Do not manually read or write `rbp`, `ebp`, `bp`, or `bpl` there.

## String Descriptors

A `str` binding is a descriptor containing pointer and length. The bytes may live in read-only compiler-emitted storage, top-level buffers, or a local buffer.

```ss
main: {
  let message:str = "Hello from a stack string\n"
  linux.print message

  rsi = message.ptr
  rdx = message.len
  linux.print "ptr = {ptr}, len = {u64}\n", rsi, rdx

  linux.exit 0
}
```

## Local Byte Buffers

Use `buf` for local writable bytes:

```ss
main: {
  buf buffer:u8(16)
  [buffer] = "Hello"

  let message:str = slice(&buffer, 5)
  linux.print message
  linux.print "\n"

  buffer[0]:u8 = 74
  linux.print message
  linux.print "\n"

  linux.exit 0
}
```

Local buffers are fixed-size and do not perform runtime bounds checks. Keep your indexed accesses within the declared capacity.

## Reading Stdin

`linux.read(stdin, destination, size)` reads bytes from stdin. It leaves the number of bytes read in `rax`:

```ss
main: {
  buf buffer:u8(1024)

  linux.print "Type something: "
  linux.read(stdin, &buffer, 1024)
  jmp .error if rax i< 0

  let input:str = slice(&buffer, rax)
  linux.print "You typed: "
  linux.print input
  linux.exit 0

.error:
  linux.print "read failed\n"
  linux.exit 1
}
```

The destination must be address-of writable memory or a 64-bit register containing an address. The size can be an immediate, integer const, 64-bit register, or 64-bit stack variable.

## Manual Push And Pop

For low-level stack manipulation, use `push` and `pop`:

```ss
main: {
  rax = 42
  push rax

  rax = 0
  pop rax


  linux.print "restored = {u64}\n", rax
  linux.exit 0
}
```

Manual stack operations must be balanced. Every reachable `ret` and local label path must have a consistent stack depth.

## Exercises

1. Store a loop counter in a stack variable and print `0` through `9`.
2. Read a line into a stack buffer and print only the first five bytes using `slice(&buffer, 5)`.
3. Use `push` and `pop` around a `call` to preserve a caller-owned register.
