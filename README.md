# barcode-rs

A barcode decoder in safe Rust for 8-bit grey images: Data Matrix, QR Code, PDF417, Code 128 and
Interleaved 2 of 5. Std only, `#![forbid(unsafe_code)]`, no panics on hostile input, and every
call runs under explicit memory and size limits with a cancel flag. Parts are Rust ports of ZXing
and zxing-cpp (Apache-2.0); see [NOTICE](NOTICE).

```toml
barcode = { git = "https://github.com/dobbo-ca/barcode-rs", rev = "<sha>" }
```

## Quick start

```rust
use barcode::{Limits, Luma, Symbology};
use std::sync::atomic::AtomicBool;

// Explicit limits: one thread, at most 64 MiB of working memory.
let limits = Limits { max_threads: 1, max_alloc: 64 << 20, ..Limits::default() };
let cancel = AtomicBool::new(false);

let image = Luma::new(&pixels, width, height, stride, &limits)?;
for code in barcode::decode(&image, &Symbology::ALL, &limits, &cancel)? {
    println!("{:?}: {}", code.symbology, code.text);
}
```

## Resource limits

| `Limits` field | Default | Unit | Error when passed |
|---|---|---|---|
| `max_width` | 65 535 | pixels | `Error::TooWide` |
| `max_height` | 65 535 | pixels | `Error::TooTall` |
| `max_pixels` | 2^26 | pixels (`width * height`) | `Error::TooManyPixels` |
| `max_alloc` | 1 GiB | bytes of working memory, the enforced peak of the call | `Error::AllocLimit` |
| `max_threads` | `available_parallelism()` | OS threads, the calling thread included | none |

`max_alloc` counts every buffer that scales with the input, charged before it is allocated; the
caller's pixel buffer and the returned results are not counted. `max_threads = 1` spawns no
thread (more threads decode the symbologies in parallel). Cancellation: set the `&AtomicBool` and
`decode` returns `Error::Cancelled`. An image with no readable symbol gives an empty `Vec`.

## More

- [docs/status.md](docs/status.md): decode rates on the public test images and known gaps.
- [docs/safety.md](docs/safety.md): hostile input and `unsafe`.
- [docs/fuzzing.md](docs/fuzzing.md): fuzz targets and schedule.
- Dependencies: none. Tests use [png-rs](https://github.com/dobbo-ca/png-rs) to load the test
  images.

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
