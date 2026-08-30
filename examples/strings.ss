// Strings in Subsea are views over bytes: ptr + len.
// The bytes can come from read-only literals, global buffer, stack buffers,
// or explicit Linux virtual memory reservations.

buf global_text:u8(32)

main: {
  linux.print "literal const/view\n"

  stack literal:str = "stack str over rodata\n"
  linux.print literal

  [global_text] = "global buffer view\n"
  stack global_view:str = slice(&global_text, 19)
  linux.print global_view

  global_text[0] = 71
  stack changed_global:str = slice(&global_text, 19)
  linux.print changed_global

  stack local_bytes:u8(32)
  [local_bytes] = "stack buffer view\n"
  stack local_view:str = slice(&local_bytes, 18)
  linux.print local_view

  local_bytes[0]:u8 = 83
  stack changed_local:str = slice(&local_bytes, 18)
  linux.print changed_local

  stack ptr:ptr = 0
  stack len:u64 = 10
  stack cap:u64 = 4096

  rax = linux.reserve(cap)
  jmp .error if rax i< 0
  ptr = rax

  [rax] = "Heap view\n"
  stack reserved_view:str = slice(rax, len)
  linux.print reserved_view

  linux.release(ptr, cap)
  jmp .error if rax i< 0

  linux.exit 0

.error:
  linux.print "string example failed\n"
  linux.exit 1
}
