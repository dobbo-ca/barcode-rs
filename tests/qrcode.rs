mod common;

/// Raise the minimum when the decoder gets better; it never goes down.
const MIN_PASSED: usize = 156;

#[test]
fn zxing_blackbox() {
    common::score(
        &[
            "qrcode-1", "qrcode-2", "qrcode-3", "qrcode-4", "qrcode-5", "qrcode-6",
        ],
        barcode::Symbology::QrCode,
        MIN_PASSED,
    );
}
