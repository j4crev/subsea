buf buf:u8(8)

main: {
  let literal:str = "literal\n"

  [buf]:u8 = 72
  [buf + 1]:u8 = 105
  let input:str = slice(&buf, 2)

  linux.print literal
  linux.print input
  linux.print "\n"

  linux.exit 0
}
