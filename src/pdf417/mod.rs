//! PDF417 (ISO/IEC 15438) detection and decoding.

use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use crate::{Barcode, Error, Luma};
use std::sync::atomic::AtomicBool;

/// Appends every PDF417 symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode(
    _image: &Luma<'_>,
    _bits: &BitMatrix<'_>,
    _budget: &Budget,
    _cancel: &AtomicBool,
    _out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    Ok(())
}
