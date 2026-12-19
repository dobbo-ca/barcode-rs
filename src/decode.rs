use crate::binarize::binarize;
use crate::budget::Budget;
use crate::{Error, Limits, Luma, datamatrix, oned, pdf417, qr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The symbologies the crate decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Symbology {
    /// QR Code, ISO/IEC 18004.
    QrCode,
    /// Data Matrix ECC 200, ISO/IEC 16022.
    DataMatrix,
    /// PDF417, ISO/IEC 15438.
    Pdf417,
    /// Code 128, ISO/IEC 15417.
    Code128,
    /// Interleaved 2 of 5, ISO/IEC 16390.
    Itf,
}

impl Symbology {
    /// Every symbology, in the order [`decode`] tries them.
    pub const ALL: [Symbology; 5] = [
        Symbology::QrCode,
        Symbology::DataMatrix,
        Symbology::Pdf417,
        Symbology::Code128,
        Symbology::Itf,
    ];
}

/// One decoded symbol.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Barcode {
    pub symbology: Symbology,
    /// The message as text. Bytes are read as the symbology's default character set
    /// (ISO-8859-1), or as the character set an ECI selects.
    pub text: String,
    /// The message bytes before any character-set mapping.
    pub bytes: Vec<u8>,
    /// The symbol's corners in image pixels: top-left, top-right, bottom-right, bottom-left as the
    /// symbol is read. A linear symbol gives the ends of the scan line that read it, twice.
    pub corners: [(f32, f32); 4],
}

/// Finds and decodes every symbol of the given symbologies in `image`.
///
/// An image with no readable symbol gives an empty `Vec`, not an error. The symbologies run in
/// parallel on up to `limits.max_threads` threads, the calling thread included. The result has the
/// same symbols in the same order for every thread count.
///
/// # Errors
///
/// [`Error::AllocLimit`] or [`Error::OutOfMemory`] if the working memory passes
/// `limits.max_alloc`, and [`Error::Cancelled`] when `cancel` is set. The image size limits are
/// checked by [`Luma::new`]. With more than one thread the symbologies share `max_alloc`, so a
/// tight limit can fail where one thread passes.
pub fn decode(
    image: &Luma<'_>,
    symbologies: &[Symbology],
    limits: &Limits,
    cancel: &AtomicBool,
) -> Result<Vec<Barcode>, Error> {
    let budget = Budget::new(limits.max_alloc);
    let bits = binarize(image, &budget, cancel)?;
    let run = |s: Symbology| -> Result<Vec<Barcode>, Error> {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut out = Vec::new();
        match s {
            Symbology::QrCode => qr::decode(image, &bits, &budget, cancel, &mut out)?,
            Symbology::DataMatrix => datamatrix::decode(image, &bits, &budget, cancel, &mut out)?,
            Symbology::Pdf417 => pdf417::decode(image, &bits, &budget, cancel, &mut out)?,
            Symbology::Code128 => oned::decode_code128(image, &bits, &budget, cancel, &mut out)?,
            Symbology::Itf => oned::decode_itf(image, &bits, &budget, cancel, &mut out)?,
        }
        Ok(out)
    };
    // Each worker takes the next symbology from `next` and stops at its first error. Indices are
    // taken in order, so every index before an error is done and the error returned is the first
    // in input order.
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(&s) = symbologies.get(i) else {
                return done;
            };
            let r = run(s);
            let stop = r.is_err();
            done.push((i, r));
            if stop {
                return done;
            }
        }
    };
    let extra = limits.max_threads.min(symbologies.len()).saturating_sub(1);
    let mut results = std::thread::scope(|scope| {
        // A thread that fails to spawn is skipped: the other workers take its symbologies.
        let handles: Vec<_> = (0..extra)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect();
        let mut all = work();
        for h in handles {
            // A worker panic is a decoder bug: pass it on to the caller.
            all.extend(h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
        }
        all
    });
    results.sort_by_key(|&(i, _)| i);
    let mut out = Vec::new();
    for (_, r) in results {
        out.extend(r?);
    }
    Ok(out)
}
