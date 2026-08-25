main: {
  r8 = 0  // state: 0=start, 1=work, 2=done

.dispatch:
  jmp .start if r8 == 0
  jmp .work if r8 == 1
  jmp .done if r8 == 2
  jmp .error

.start:
  linux.print "start\n"
  r8 = 1
  jmp .dispatch

.work:
  r9 = 41
  r9 = r9 + 1
  jmp .error if r9 != 42
  r8 = 2
  jmp .dispatch

.done:
  linux.print "done\n"
  linux.exit 0

.error:
  linux.print "error\n"
  linux.exit 1
}
