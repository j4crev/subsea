buf buffer:u8(1)

main: {
  r10 = 7
  stack input:str = slice(&buffer, 0)
  linux.print r10
  linux.print "\n"
  linux.exit 0
}
