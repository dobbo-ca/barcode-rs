//! The working-memory ledger of one call. Every buffer whose size depends on the input is charged
//! here before it is allocated, and released when it is dropped.

use crate::Error;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct Budget {
    limit: usize,
    used: AtomicUsize,
    peak: AtomicUsize,
}

impl Budget {
    pub(crate) fn new(limit: usize) -> Self {
        Budget {
            limit,
            used: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    pub(crate) fn charge(&self, bytes: usize) -> Result<Charge<'_>, Error> {
        let mut used = self.used.load(Ordering::Relaxed);
        loop {
            let next = used
                .checked_add(bytes)
                .filter(|&n| n <= self.limit)
                .ok_or(Error::AllocLimit)?;
            match self
                .used
                .compare_exchange_weak(used, next, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => {
                    self.peak.fetch_max(next, Ordering::Relaxed);
                    return Ok(Charge {
                        budget: self,
                        bytes,
                    });
                }
                Err(now) => used = now,
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn used(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }
}

pub(crate) struct Charge<'a> {
    budget: &'a Budget,
    bytes: usize,
}

impl Drop for Charge<'_> {
    fn drop(&mut self) {
        self.budget.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// A `Vec` whose memory stays charged to a [`Budget`] until it is dropped.
pub(crate) struct Buf<'a, T> {
    vec: Vec<T>,
    _charge: Charge<'a>,
}

impl<'a, T: Clone> Buf<'a, T> {
    pub(crate) fn filled(budget: &'a Budget, len: usize, value: T) -> Result<Self, Error> {
        let bytes = len.checked_mul(size_of::<T>()).ok_or(Error::AllocLimit)?;
        let charge = budget.charge(bytes)?;
        let mut vec = Vec::new();
        vec.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)?;
        vec.resize(len, value);
        Ok(Buf {
            vec,
            _charge: charge,
        })
    }
}

impl<T> Deref for Buf<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.vec
    }
}

impl<T> DerefMut for Buf<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.vec
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charges_release_on_drop_and_peak_stays() {
        let b = Budget::new(100);
        {
            let _a = Buf::filled(&b, 60, 0u8).unwrap();
            assert_eq!(b.used(), 60);
            assert_eq!(Buf::filled(&b, 41, 0u8).err(), Some(Error::AllocLimit));
            let _c = Buf::filled(&b, 10, 0u32).unwrap();
            assert_eq!(b.used(), 100);
        }
        assert_eq!(b.used(), 0);
        assert_eq!(b.peak(), 100);
    }

    #[test]
    fn size_overflow_is_a_limit_error() {
        let b = Budget::new(usize::MAX);
        assert_eq!(
            Buf::filled(&b, usize::MAX, 0u32).err(),
            Some(Error::AllocLimit)
        );
    }
}
