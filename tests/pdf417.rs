mod common;

use barcode::{Limits, Luma, Symbology};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 58;

#[test]
fn zxing_blackbox() {
    common::score(
        &["pdf417-1", "pdf417-2", "pdf417-3", "pdf417-4"],
        barcode::Symbology::Pdf417,
        MIN_PASSED,
    );
}

/// A symbol turned by a quarter, half or three-quarter turn reads the same.
#[test]
fn rotated_symbols() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zxing/pdf417-1");
    let (px, w, h) = common::load_luma(&root.join("01.png"));
    let want = std::fs::read_to_string(root.join("01.txt")).unwrap();
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);
    for turn in 1..4 {
        let (rw, rh) = if turn == 2 { (w, h) } else { (h, w) };
        let rotated: Vec<u8> = (0..rw * rh)
            .map(|i| {
                let (x, y) = (i % rw, i / rw);
                let (sx, sy) = match turn {
                    1 => (y, h - 1 - x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (w - 1 - y, x),
                };
                px[sy * w + sx]
            })
            .collect();
        let image = Luma::new(&rotated, rw, rh, rw, &limits).unwrap();
        let found = barcode::decode(&image, &[Symbology::Pdf417], &limits, &cancel).unwrap();
        assert!(found.iter().any(|b| b.text == want), "turn {turn}");
    }
}
