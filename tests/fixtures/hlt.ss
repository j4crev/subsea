main: {
.hang:
  asm `hlt`
  jmp .hang
}
