//! Character sets more than one symbology maps.

/// Appends UTF-16BE bytes (ECI 25). A lone surrogate becomes U+FFFD; an odd last byte is read as
/// the high half of a unit.
pub(crate) fn push_utf16be(text: &mut String, b: &[u8]) {
    let units = b
        .chunks(2)
        .map(|c| (u16::from(c[0]) << 8) | u16::from(*c.get(1).unwrap_or(&0)));
    text.extend(char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
}
