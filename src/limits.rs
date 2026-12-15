/// Resource limits for one call. Every public entry point takes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Largest image width in pixels. Default 65 535. Error: [`Error::TooWide`](crate::Error::TooWide).
    pub max_width: usize,
    /// Largest image height in pixels. Default 65 535. Error: [`Error::TooTall`](crate::Error::TooTall).
    pub max_height: usize,
    /// Largest `width * height`. Default 2^26 (64 Mi pixels).
    /// Error: [`Error::TooManyPixels`](crate::Error::TooManyPixels).
    pub max_pixels: usize,
    /// Peak working memory of one call in bytes, all threads together, charged before each
    /// allocation. The caller's input buffer is not counted. Default 1 GiB.
    /// Error: [`Error::AllocLimit`](crate::Error::AllocLimit).
    pub max_alloc: usize,
    /// Most OS threads one call uses, the calling thread included. 1 spawns no thread.
    /// Default: `std::thread::available_parallelism()`.
    pub max_threads: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_width: 65_535,
            max_height: 65_535,
            max_pixels: 1 << 26,
            max_alloc: 1 << 30,
            max_threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
        }
    }
}
