main: {
  buf buffer:u8(16)
  [buffer] = "Hello"

  let message:str = slice(&buffer, 5)
  linux.print message
  linux.print "\n"

  buffer[0]:u8 = 74
  linux.print message
  linux.print "\n"

  linux.exit 0
}
