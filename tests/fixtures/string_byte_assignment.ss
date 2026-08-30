buf buffer:u8(16)

main: {
  const hi = "Hi\n"
  [buffer] = hi
  buffer[3] = "Bye\n"

  stack first:str = slice(&buffer, 3)
  linux.print first

  stack second:str = slice(&buffer[3], 4)
  linux.print second

  linux.exit 0
}
