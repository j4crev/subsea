// Strings in Subsea are views over bytes: ptr + len.
// The bytes can come from read-only literals, global buffers, local buffers,
// or explicit Linux virtual memory reservations.

buf global_text:u8(32)

main: {
  linux.print "literal const/view\n"

  let literal:str = "stack str over rodata\n"
  linux.print literal

  [global_text] = "global buffer view\n"
  let global_view:str = slice(&global_text, 19)
  linux.print global_view

  global_text[0] = 71
  let changed_global:str = slice(&global_text, 19)
  linux.print changed_global

  buf local_bytes:u8(32)
  [local_bytes] = "stack buffer view\n"
  let local_view:str = slice(&local_bytes, 18)
  linux.print local_view

  local_bytes[0]:u8 = 83
  let changed_local:str = slice(&local_bytes, 18)
  linux.print changed_local

  let mut pointer:ptr = 0
  let mut len:u64 = 10
  let mut cap:u64 = 4096

  rax = linux.reserve(cap)
  jmp .error if rax i< 0
  pointer = rax

  [rax] = "Heap view\n"
  let reserved_view:str = slice(rax, len)
  linux.print reserved_view

  linux.release(pointer, cap)
  jmp .error if rax i< 0

  linux.exit 0

.error:
  linux.print "string example failed\n"
  linux.exit 1
}
