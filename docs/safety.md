# Safety and hostile input

- The crate has `#![forbid(unsafe_code)]` and no SIMD. If a kernel ever needs `unsafe`, this page
  lists it with its entry checks and tests.
- Non-test code denies `unwrap`, `expect`, `panic!`, `todo!` and `unimplemented!`.
- `Luma::new` checks the geometry and the pixel limits before anything else runs.
- Every buffer whose size depends on the input is charged to the call's `max_alloc` ledger before
  it is allocated (`try_reserve_exact`), and released when it is dropped.
- Reed-Solomon correction works in fixed 256-entry arrays and allocates nothing.
- Bit-grid reads outside the grid return "light", so a detector that samples past an edge cannot
  panic.
- Every decoder bounds its loops (candidates, retries, scan rows, codewords) and checks the cancel
  flag per candidate and per scan row. A candidate that fails to decode is skipped; only resource
  errors are returned.
- Fuzzing: see [fuzzing.md](fuzzing.md).
