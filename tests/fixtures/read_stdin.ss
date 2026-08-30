buf buffer:u8(1024)

main: {
  linux.read(stdin, &buffer, 1024)
  stack input:str = slice(&buffer, rax)
  linux.print input
  linux.exit 0
}
