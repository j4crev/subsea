let mut flag:u64 = 0

export check_flag: {
  jmp .done if flag == 0
  ret

.done:
  ret
}
