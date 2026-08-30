buf buffer:u8(8)

main: {
  stack literal:str = "literal\n"

  [buffer]:u8 = 72
  [buffer + 1]:u8 = 105
  stack input:str = slice(&buffer, 2)

  linux.print literal
  linux.print input
  linux.print "\n"

  linux.exit 0
}
