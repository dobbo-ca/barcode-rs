//! Barcode decoder in safe Rust: Data Matrix, QR, PDF417, Code 128 and Interleaved 2 of 5.
//!
//! The input is an 8-bit grey (luma) image. Every call takes [`Limits`] and a cancel flag.
//!
//! # Resource limits
//!
//! `max_alloc` is the peak working memory of one call, charged before each allocation.
//! `max_threads = 1` runs on the calling thread and spawns no thread.
//!
//! ```
//! use barcode::{Limits, Luma};
//!
//! let limits = Limits { max_threads: 1, max_alloc: 64 << 20, ..Limits::default() };
//! let pixels = vec![255u8; 64 * 48];
//! let image = Luma::new(&pixels, 64, 48, 64, &limits)?;
//! assert_eq!((image.width(), image.height()), (64, 48));
//! # Ok::<(), barcode::Error>(())
//! ```
#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented
    )
)]
// ponytail: the core modules have no caller until the first symbology decoder lands; remove this
// then.
#![cfg_attr(not(test), allow(dead_code))]

mod binarize;
mod bitmatrix;
mod budget;
mod datamatrix;
mod decode;
mod error;
mod image;
mod limits;
mod oned;
mod pdf417;
mod qr;
mod reed_solomon;

pub use decode::{Barcode, Symbology, decode};
pub use error::Error;
pub use image::Luma;
pub use limits::Limits;
