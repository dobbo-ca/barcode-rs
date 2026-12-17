mod common;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 57;

#[test]
fn zxing_blackbox() {
    common::score(
        &["datamatrix-1", "datamatrix-2", "datamatrix-3"],
        barcode::Symbology::DataMatrix,
        MIN_PASSED,
    );
}
