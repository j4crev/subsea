main: {
  al = 83  // S
  asm `out 0xe9, al`

.hang:
  asm `hlt`
  jmp .hang
}
