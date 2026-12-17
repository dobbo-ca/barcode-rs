mod common;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 0;

#[test]
fn zxing_blackbox() {
    common::score(
        &["pdf417-1", "pdf417-2", "pdf417-3", "pdf417-4"],
        barcode::Symbology::Pdf417,
        MIN_PASSED,
    );
}
