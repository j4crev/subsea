main: {
  x0 = 1
  asm `nop`
.halt:
  jmp .halt
}
