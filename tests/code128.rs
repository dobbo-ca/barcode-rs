mod common;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 48;

#[test]
fn zxing_blackbox() {
    common::score(
        &["code128-1", "code128-2", "code128-3"],
        barcode::Symbology::Code128,
        MIN_PASSED,
    );
}
