# Lesson 1: First Program

This lesson teaches the shape of a Subsea program: `main`, printing, constants, and process exit.

## The Smallest Useful Program

Create `hello.ss`:

```ss
main: {
  linux.print "Hello from Subsea!\n"
  linux.exit 0
}
```

Run it:

```sh
subsea run hello.ss
```

Expected output:

```text
Hello from Subsea!
```

Every program needs a top-level `main` function. On Linux, Subsea emits `main` as the process entry point. That means `main` is not called by another function, so it cannot `ret` (return). End reachable paths with `linux.exit`, an equivalent terminating syscall, or an unconditional jump to non-returning code.

## Constants

Use `const` for compile-time bindings inside a function:

```ss
main: {
  const message = "Hello through a binding!\n"
  linux.print message
  linux.exit 0
}
```

Integer constants are inlined when used as operands:

```ss
main: {
  const answer = 42
  rax = answer
  linux.print "answer = {i64}\n", rax
  linux.exit 0
}
```

String constants are not integer addresses. They can be printed, and they expose `.ptr` and `.len` when you need their address and byte length later.

## Printing Values

`linux.print` does not add a newline automatically:

```ss
main: {
  rax = -42
  rbx = 42

  linux.print "signed = {i64}\n", rax
  linux.print "unsigned = {u64}\n", rbx
  linux.print "hex = {x}\n", rbx
  linux.print "binary = {b}\n", rbx
  linux.exit 0
}
```

Registers do not carry signedness. Use an explicit placeholder such as `{i64}` or `{u64}` when printing register values.

## Exercises

1. Print your name and exit with code `0`.
2. Store `123` in `rax` and print it as signed decimal, unsigned decimal, and hex.
3. Run `subsea emit-asm --annotate hello.ss` and find where `linux.print` lowered to Linux syscalls.
