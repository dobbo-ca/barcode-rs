# barcode-rs

A barcode decoder in safe Rust for 8-bit grey images: Data Matrix, QR Code, PDF417, Code 128 and
Interleaved 2 of 5. Std only, `#![forbid(unsafe_code)]`, no panics on hostile input, and every
call runs under explicit memory, size and thread limits with a cancel flag.

Work in progress: the core (image checks, binarizer, Reed-Solomon) is in place, the symbology
decoders are not yet. See [docs/status.md](docs/status.md).

```toml
barcode = { git = "https://github.com/dobbo-ca/barcode-rs", rev = "<sha>" }
```

## Quick start

```rust
use barcode::{Limits, Luma};

// Explicit limits: one thread, at most 64 MiB of working memory.
let limits = Limits { max_threads: 1, max_alloc: 64 << 20, ..Limits::default() };
let image = Luma::new(&pixels, width, height, stride, &limits)?;
```

## Resource limits

| `Limits` field | Default | Unit | Error when passed |
|---|---|---|---|
| `max_width` | 65 535 | pixels | `Error::TooWide` |
| `max_height` | 65 535 | pixels | `Error::TooTall` |
| `max_pixels` | 2^26 | pixels (`width * height`) | `Error::TooManyPixels` |
| `max_alloc` | 1 GiB | bytes of working memory, the enforced peak of the call | `Error::AllocLimit` |
| `max_threads` | `available_parallelism()` | OS threads, the calling thread included | none |

`max_alloc` counts every buffer that scales with the input, charged before it is allocated, for
all threads together; the caller's pixel buffer is not counted. `max_threads = 1` spawns no
thread. Cancellation: set the `&AtomicBool` that a decode call takes and it returns
`Error::Cancelled`.

## More

- [docs/status.md](docs/status.md): what is done and what is next.
- [docs/safety.md](docs/safety.md): hostile input and `unsafe`.

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
