# Status

| Step | Content | State |
|---|---|---|
| 1 | Core: `Limits`, `Error`, `Luma`, memory ledger, local binarizer, bit grid, Reed-Solomon GF(256) | done |
| 2 | QR Code | done |
| 3 | Data Matrix ECC 200 (square, rectangular and DMRE sizes) | done |
| 4 | Code 128 and Interleaved 2 of 5 | done |
| 5 | PDF417 (Reed-Solomon GF(929) with erasures) | done |
| 6 | Fuzz targets, decode-rate score on public test images in CI | done |

## Decode rate

The ZXing blackbox images in `tests/data/zxing` (Apache-2.0), read at their stored orientation.
Each `tests/<symbology>.rs` asserts the count below as a minimum, so a regression fails CI.

| Symbology | Read | Sets |
|---|---|---|
| QR Code | 156 / 179 | qrcode-1 to 6 |
| Data Matrix | 57 / 59 | datamatrix-1 to 3 |
| PDF417 | 58 / 58 | pdf417-1 to 3 (pdf417-4 has no expected text) |
| Code 128 | 48 / 49 | code128-1 to 3 |
| Interleaved 2 of 5 | 28 / 28 | itf-1, itf-2 |

The misses are blurred or bent photos, symbols of about 2 pixels per module, and art codes with no
quiet zone.

## Known gaps

- `max_threads` is accepted but every call runs on the calling thread today.
- Data Matrix reports one symbol per image and does not read white-on-black symbols.
- ECIs other than UTF-8, UTF-16BE and ISO-8859-1 give ISO-8859-1 text; `bytes` is always exact.
- Interleaved 2 of 5 has no check digit, so a misread row of an allowed length can give a wrong
  result, as in other readers.
