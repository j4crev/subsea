# Lesson 7: Floating Point And Intrinsics

Subsea supports scalar floating-point operations through target floating registers and explicit widths.

## Floating Memory And XMM Registers

```ss
let mut left:f64 = 1.5
let mut right:f64 = 2.25
let mut result:f64 = 0.0

main: {
  xmm0 = left
  xmm1 = right
  xmm0 = xmm0 f64+ xmm1
  result = xmm0

  linux.exit 0
}
```

Floating-point runtime printing is not supported yet, so this program stores the result and exits. Use `emit-asm --annotate` to inspect the generated floating-point operations.

Supported scalar floating operators are `f32+`, `f32-`, `f32*`, `f32/`, `f64+`, `f64-`, `f64*`, and `f64/`.

## Float Constants And Stack Variables

Floating-point constants need an explicit `f32` or `f64` width:

```ss
main: {
  const ratio:f64 = 1.5
  let mut value:f64 = 2.0

  xmm0 = value
  xmm0 = xmm0 f64* ratio
  value = xmm0

  linux.exit 0
}
```

## Casts

Cast integers into floating registers with `::f32` or `::f64`:

```ss
main: {
  rax = 42
  xmm0 = rax::f64
  linux.exit 0
}
```

Cast floating operands into integer registers with integer widths. Float-to-int casts truncate toward zero:

```ss
let mut value:f64 = 42.9

main: {
  rax = [value]::i64
  linux.print "truncated = {i64}\n", rax
  linux.exit 0
}
```

NaN, negative unsigned values, and out-of-range runtime values error.

## Floating Comparisons

Plain comparison operators work when the float width can be inferred from memory:

```ss
let mut threshold:f64 = 10.0

main: {
  rax = 12
  xmm0 = rax::f64

  jmp .large if xmm0 > [threshold]
  linux.exit 1

.large:
  linux.print "large\n"
  linux.exit 0
}
```

Use width-prefixed operators when comparing XMM registers or literals:

```ss
jmp .less if xmm0 f64< xmm1
jmp .less if xmm0 f64< 2.0
```

Floating comparisons are ordered. If either operand is NaN, the jump is not taken.

## Typed Intrinsics

Typed intrinsic calls are whole right-hand-side assignment values:

```ss
main: {
  rax = min(10, 20):u64
  rbx = max(10, 20):u64
  rcx = sqrt(81):u64

  linux.print "min = {u64}\n", rax
  linux.print "max = {u64}\n", rbx
  linux.print "sqrt = {u64}\n", rcx
  linux.exit 0
}
```

Floating intrinsics use `f32` or `f64` widths:

```ss
let mut value:f64 = 9.0
let mut result:f64 = 0.0

main: {
  xmm0 = sqrt(value):f64
  xmm1 = floor(1.75):f64
  result = xmm0
  linux.exit 0
}
```

Supported typed intrinsics are `min`, `max`, `sqrt`, `round`, `floor`, `ceil`, and `trunc`. Integer `round` is not implemented yet.

## Exercises

1. Cast an integer in `rax` to `f64`, add `0.5`, and store the result in `let mut result:f64`.
2. Use `sqrt(144):u64` and print the integer result.
3. Compare two `f64` memory values and exit with code `0` if the first is smaller, otherwise `1`.
