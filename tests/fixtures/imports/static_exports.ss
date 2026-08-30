export let mut shared:u64 = 42
let mut hidden:u64 = 7

export data metadata section ".metadata" {
  u64 1
}

data hidden_metadata section ".metadata" {
  u64 2
}
