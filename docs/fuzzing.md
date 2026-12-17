# Fuzzing

`tests/fuzz` is a cargo-fuzz crate with one target per symbology (`qr`, `datamatrix`, `pdf417`,
`code128`, `itf`). Each input is a width byte and raw grey pixels; the target calls
`barcode::decode` with `max_alloc = 64 MiB` and one thread.

`.github/workflows/fuzz.yml` runs weekly (Tuesday 00:23 UTC) and on `workflow_dispatch`, on x86_64
and arm64, two jobs at a time, with AddressSanitizer, `-rss_limit_mb=2048 -malloc_limit_mb=512`
and `max_total_time` from the dispatch input (default 600 s per target). The corpus is kept in the
Actions cache between runs; crashes are uploaded as artifacts.

```sh
cargo +nightly fuzz run --fuzz-dir tests/fuzz qr
```
