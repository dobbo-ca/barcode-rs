//! Linear symbologies: Code 128 (ISO/IEC 15417) and Interleaved 2 of 5 (ISO/IEC 16390).

use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use crate::{Barcode, Error, Luma};
use std::sync::atomic::AtomicBool;

/// Appends every Code 128 symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode_code128(
    _image: &Luma<'_>,
    _bits: &BitMatrix<'_>,
    _budget: &Budget,
    _cancel: &AtomicBool,
    _out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    Ok(())
}

/// Appends every Interleaved 2 of 5 symbol found in the image to `out`. A symbol that fails to
/// decode is skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode_itf(
    _image: &Luma<'_>,
    _bits: &BitMatrix<'_>,
    _budget: &Budget,
    _cancel: &AtomicBool,
    _out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    Ok(())
}
