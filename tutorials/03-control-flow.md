# Lesson 3: Control Flow

Subsea control flow is built from local labels, jumps, comparisons, calls, and returns. This lesson focuses on labels and jumps.

## Local Labels

Local labels start with `.` and are scoped to the current function:

```ss
main: {
  rbx = 5

.loop:
  linux.print "{u64}\n", rbx
  rbx = rbx - 1
  jmp .loop
}
```

This is an infinite loop. Execution continues through labels naturally unless a control-flow instruction changes it.

## Conditional Jumps

Add an `if` condition to a jump:

```ss
main: {
  rbx = 5

.loop:
  linux.print "{u64}\n", rbx
  jmp .done if rbx == 1

  rbx = rbx - 1
  jmp .loop

.done:
  linux.print "Liftoff!\n"
  linux.exit 0
}
```

Integer ordered comparisons require signedness:

```ss
jmp .negative if rax i< 0
jmp .large if rax u>= 100
```

Use `i<`, `i<=`, `i>`, and `i>=` for signed comparisons. Use `u<`, `u<=`, `u>`, and `u>=` for unsigned comparisons. Equality and inequality use `==` and `!=`.

## Condition Results

Comparisons can produce `1` or `0`; essentially a true or false.

```ss
main: {
  rdi = 10
  rsi = 20
  rax = rdi u< rsi

  linux.print "is less = {u64}\n", rax
  linux.exit 0
}
```

## Conditional Assignment

An assignment can be guarded with `if`:

```ss
main: {
  rax = 10
  rbx = 99 if rax == 10
  rcx = 77 if rax == 0

  linux.print "rbx = {u64}\n", rbx
  linux.print "rcx = {u64}\n", rcx
  linux.exit 0
}
```

The destination only changes when the condition is true.

## Bit Tests

Use bitwise-and conditions to test flags and alignment:

```ss
main: {
  rax = 16
  jmp .aligned if rax & 15 == 0
  linux.exit 1

.aligned:
  linux.print "aligned\n"
  linux.exit 0
}
```

The mask after `&` must be an immediate integer, and the comparison must be `== 0` or `!= 0`.

## Common Loop Shapes

Count up:

```ss
main: {
  r8 = 0
  r9 = 10

.loop:
  jmp .done if r8 u>= r9
  linux.print "{u64}\n", r8
  r8 = r8 + 1
  jmp .loop

.done:
  linux.exit 0
}
```

Guard clause:

```ss
main: {
  rax = 0
  jmp .error if rax == 0

  linux.print "success\n"
  linux.exit 0

.error:
  linux.print "error\n"
  linux.exit 1
}
```

## Exercises

1. Count down from `10` to `1`, then print `done`.
2. Set `rax` to `1` if `rbx` is signed-negative, otherwise leave it at `0`.
3. Write a loop that skips printing odd values by testing `r8 & 1 != 0`.
