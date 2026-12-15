use std::fmt;

/// Every error the crate returns. Each limit has its own variant, so a caller can match on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The image is wider than `Limits::max_width`.
    TooWide,
    /// The image is taller than `Limits::max_height`.
    TooTall,
    /// `width * height` is more than `Limits::max_pixels`.
    TooManyPixels,
    /// The call needs more working memory than `Limits::max_alloc`.
    AllocLimit,
    /// The allocator refused memory that the limits allowed.
    OutOfMemory,
    /// The cancel flag was set.
    Cancelled,
    /// The pixel buffer, width, height and stride do not agree.
    InvalidImage,
    /// A codeword block has more errors than its error correction can fix.
    Uncorrectable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::TooWide => "image wider than Limits::max_width",
            Error::TooTall => "image taller than Limits::max_height",
            Error::TooManyPixels => "image has more pixels than Limits::max_pixels",
            Error::AllocLimit => "working memory above Limits::max_alloc",
            Error::OutOfMemory => "allocation failed",
            Error::Cancelled => "cancelled",
            Error::InvalidImage => "pixel buffer does not match width, height and stride",
            Error::Uncorrectable => "too many codeword errors to correct",
        })
    }
}

impl std::error::Error for Error {}
