# Lesson 4: Memory And Pointers

Subsea gives you explicit static memory, pointer arithmetic, address-of, string views, and compile-time layout constants.

## Static Memory

Top-level `let mut` and `buf` declarations allocate writable storage for the lifetime of the program:

```ss
let mut count:u64 = 0
buf bytes:u8(16)
buf values:u16 = [10, 20, 30]

main: {
  count = 42
  rax = count
  linux.print "count = {u64}\n", rax
  linux.exit 0
}
```

Scalar `let` bindings load and store through the bare name. Bracketed memory forms load from or store through declared contiguous storage:

```ss
buf values:u64(4)

main: {
  values[0] = 10
  values[8] = 20
  rax = values[8]

  linux.print "second = {u64}\n", rax
  linux.exit 0
}
```

Offsets are byte offsets. `values[8]` is the second `u64`, not element index `8`.

## Address-Of

Use `&` to compute an address without reading memory:

```ss
buf buffer:u8(128)

main: {
  rsi = &buffer
  rdx = 128
  linux.print "buffer address = {ptr}\n", rsi
  linux.exit 0
}
```

Use `&name[offset]` for the address of indexed memory:

```ss
rsi = &buf[10]
```

## Raw Memory Operands

When a register contains an address, use brackets to load or store through it:

```ss
buf buffer:u8(16)

main: {
  rax = &buffer
  [rax]:u8 = 72
  [rax + 1]:u8 = 105
  [rax + 2]:u8 = 10

  let text:str = slice(&buffer, 3)
  linux.print text
  linux.exit 0
}
```

Raw memory through a register needs an explicit width when the compiler cannot infer it:

```ss
[rax]:u8 = 72
rbx = [rax]:u64
```

## Strings And Slices

String literals assigned to writable memory copy bytes. No implicit NUL terminator is added:

```ss
buf text:u8(16)

main: {
  [text] = "Hello"
  text[0] = 74

  let message:str = slice(&text, 5)
  linux.print message
  linux.print "\n"
  linux.exit 0
}
```

`slice(ptr, len)` creates a string descriptor over existing bytes. It does not copy or allocate.

## Scaled Indexing

Use scaled register indexes for array-like access:

```ss
buf values:u64 = [3, 5, 8, 13]

main: {
  r8 = 2
  rax = values[r8 * 8]
  linux.print "value = {u64}\n", rax
  linux.exit 0
}
```

Supported scale values are `1`, `2`, `4`, and `8`.

## Layouts

`layout` defines compile-time offsets, size, and alignment. It does not create a runtime object by itself:

```ss
layout Header {
  tag:u8
  length:u32
  location:ptr
}

buf header:u8(Header)

main: {
  [header + Header.tag]:u8 = 1
  [header + Header.length]:u32 = 1024
  eax = [header + Header.length]:u32

  linux.print "length = {u32}\n", eax
  linux.exit 0
}
```

Layouts are useful when you need C-like or hardware-specified byte layouts while keeping offsets named.

## Exercises

1. Create a `u64` array of four numbers and print their sum.
2. Copy `"Subsea\n"` into a `u8` buffer and print it with `slice`.
3. Define a layout with two `u16` fields and one `u64` field, then store and load each field.
