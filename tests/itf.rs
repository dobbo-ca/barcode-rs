mod common;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 28;

#[test]
fn zxing_blackbox() {
    common::score(&["itf-1", "itf-2"], barcode::Symbology::Itf, MIN_PASSED);
}
