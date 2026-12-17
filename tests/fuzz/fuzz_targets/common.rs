// Shared by every target: the first byte picks the width (1 to 256), the rest are the pixels. The
// limits are tight, so an allocation outside them is an error, and libFuzzer's -malloc_limit_mb is
// the backstop.
use barcode::{Limits, Luma, Symbology};
use std::sync::atomic::AtomicBool;

pub fn run(data: &[u8], symbology: Symbology) {
    let Some((&w, px)) = data.split_first() else {
        return;
    };
    let width = usize::from(w) + 1;
    let height = px.len() / width;
    let limits = Limits {
        max_alloc: 64 << 20,
        max_threads: 1,
        ..Limits::default()
    };
    let Ok(image) = Luma::new(px, width, height, width, &limits) else {
        return;
    };
    let _ = barcode::decode(&image, &[symbology], &limits, &AtomicBool::new(false));
}
