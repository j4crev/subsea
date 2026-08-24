# Lesson 2: Registers And Arithmetic

Subsea keeps real machine registers visible, but replaces many instruction sequences with readable assignment syntax.

## Register Assignment

```ss
main: {
  rax = 10
  rbx = rax
  rax = rax + 5
  rax = rax - 1

  linux.print "rax = {i64}\n", rax
  linux.exit 0
}
```

The left side is the destination that changes. The right side is the value to compute or move.

## Integer Expressions

Subsea supports common arithmetic with normal precedence:

```ss
main: {
  rax = 10
  rbx = (rax + 3) * 4
  rcx = rbx ** 2

  linux.print "rbx = {u64}\n", rbx
  linux.print "rcx = {u64}\n", rcx
  linux.exit 0
}
```

Use explicit signedness for division and modulo. Plain `/` and `%` are rejected because the compiler needs to know whether the operation is signed or unsigned.

Here, we're storing the "answer" in `rax`, because that's where the emitted Assembly will store the quotient anyway, and any remainder for division and modulo are stored in `rdx`.

```ss
main: {
  rax = 100 u/ 9

  linux.print "quotient = {u64}\n", rax
  linux.print "remainder = {u64}\n", rdx
  linux.exit 0
}
```

## Bitwise Operations

```ss
main: {
  rax = 0b1010
  rbx = 0b1100

  rcx = rax & rbx
  rdx = rax | rbx
  r8 = rax ^ rbx
  r9 = rax << 2

  linux.print "and = {b}\n", rcx
  linux.print "or = {b}\n", rdx
  linux.print "xor = {b}\n", r8
  linux.print "shifted = {b}\n", r9
  linux.exit 0
}
```

Shift counts must be immediates or `cl` on x86-64:

```ss
rax = rax << 1
rax = rax << cl
```

## Widths And Conversion

Register names determine width: `rax` is 64-bit, `eax` is 32-bit, `ax` is 16-bit, and `al` is 8-bit.

Narrowing truncates to the low bits:

```ss
main: {
  rax = 257
  al = rax
  linux.print "low byte = {u8}\n", al
  linux.exit 0
}
```

Widening requires an explicit conversion:

```ss
main: {
  al = -1
  rax = al::sx
  rbx = al::zx

  linux.print "signed extension = {i64}\n", rax
  linux.print "zero extension = {u64}\n", rbx
  linux.exit 0
}
```

Use `::sx` to sign-extend and `::zx` to zero-extend. Subsea rejects implicit widening because it cannot guess how you want the upper bits filled.

## Register Pairs

Some hardware operations naturally use `rdx:rax`:

```ss
main: {
  rdx:rax = 100 u* 25
  linux.print "low product = {u64}\n", rax
  linux.print "high product = {u64}\n", rdx
  linux.exit 0
}
```

Pair operands use `high:low` order. Widened multiply and divide write to `rdx:rax`; other destination pairs are not accepted for those operations.

## Scratch Register Rule

Some expression lowering uses scratch registers such as `r8`, `r9`, `r10`, and `r11`. Do not depend on those registers being preserved across complex arithmetic, power, widened multiply/divide, or runtime helpers unless the feature explicitly documents preservation.

## Exercises

1. Compute `(7 + 5) * 3` into `rax` and print it.
2. Print the low byte of `1025`.
3. Try `rax = al` and confirm the compiler rejects implicit widening. Then fix it with `al::zx` or `al::sx`.
