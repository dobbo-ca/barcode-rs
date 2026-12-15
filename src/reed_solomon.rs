//! Reed-Solomon error correction over GF(2^8), as QR (ISO/IEC 18004) and Data Matrix
//! (ISO/IEC 16022) use it: syndromes, Berlekamp-Massey, Chien search and Forney.
//!
//! A block is the codewords as stored in the symbol: `block[0]` is the coefficient of the highest
//! power, the last `ec_len` codewords are the check codewords. Every work array has a fixed size
//! of 256 (a block has at most 255 codewords), so correction allocates nothing.

use crate::Error;

pub(crate) struct Field {
    exp: [u8; 512],
    log: [u8; 256],
    /// The exponent of the first root of the generator polynomial.
    base: usize,
}

/// QR: x^8 + x^4 + x^3 + x^2 + 1, generator roots from alpha^0.
pub(crate) static QR: Field = Field::new(0x11d, 0);
/// Data Matrix: x^8 + x^5 + x^3 + x^2 + 1, generator roots from alpha^1.
pub(crate) static DATA_MATRIX: Field = Field::new(0x12d, 1);

impl Field {
    const fn new(poly: u16, base: usize) -> Self {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        let mut i = 0;
        while i < 255 {
            exp[i] = x as u8;
            exp[i + 255] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= poly;
            }
            i += 1;
        }
        Field { exp, log, base }
    }

    fn alpha(&self, e: usize) -> u8 {
        self.exp[e % 255]
    }

    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[usize::from(self.log[usize::from(a)]) + usize::from(self.log[usize::from(b)])]
        }
    }

    /// `None` when `b` is 0.
    fn div(&self, a: u8, b: u8) -> Option<u8> {
        if b == 0 {
            None
        } else if a == 0 {
            Some(0)
        } else {
            Some(
                self.exp[usize::from(self.log[usize::from(a)]) + 255
                    - usize::from(self.log[usize::from(b)])],
            )
        }
    }

    /// Corrects `block` in place and returns the number of codewords it changed.
    ///
    /// # Errors
    ///
    /// [`Error::Uncorrectable`] if the block has more errors than `ec_len / 2`, or if the
    /// arguments do not describe a block (`ec_len` 0 or above the length, more than 255
    /// codewords). The block is unchanged then.
    #[allow(clippy::needless_range_loop)] // the index form follows the textbook equations
    pub(crate) fn correct(&self, block: &mut [u8], ec_len: usize) -> Result<usize, Error> {
        let n = block.len();
        if n > 255 || ec_len == 0 || ec_len > n {
            return Err(Error::Uncorrectable);
        }

        // S_j = r(alpha^(base + j)).
        let mut synd = [0u8; 256];
        let mut clean = true;
        for j in 0..ec_len {
            let a = self.alpha(self.base + j);
            let s = block.iter().fold(0u8, |s, &c| self.mul(s, a) ^ c);
            synd[j] = s;
            clean &= s == 0;
        }
        if clean {
            return Ok(0);
        }

        // Berlekamp-Massey: the error locator lambda (lowest power first) and its degree l.
        let mut lambda = [0u8; 256];
        let mut prev = [0u8; 256];
        lambda[0] = 1;
        prev[0] = 1;
        let (mut l, mut shift, mut last) = (0usize, 1usize, 1u8);
        for i in 0..ec_len {
            let mut d = synd[i];
            for k in 1..=l {
                d ^= self.mul(lambda[k], synd[i - k]);
            }
            if d == 0 {
                shift += 1;
                continue;
            }
            let coef = self.div(d, last).ok_or(Error::Uncorrectable)?;
            let before = lambda;
            for k in 0..256usize.saturating_sub(shift) {
                lambda[k + shift] ^= self.mul(coef, prev[k]);
            }
            if 2 * l <= i {
                l = i + 1 - l;
                prev = before;
                last = d;
                shift = 1;
            } else {
                shift += 1;
            }
        }
        if 2 * l > ec_len {
            return Err(Error::Uncorrectable);
        }

        // Chien search: position i holds the coefficient of x^(n - 1 - i); it is in error when
        // lambda(alpha^-(n - 1 - i)) = 0.
        let mut positions = [0usize; 128];
        let mut found = 0;
        for i in 0..n {
            let inv = self.alpha(255 - (n - 1 - i) % 255);
            let v = (0..=l).rev().fold(0u8, |v, k| self.mul(v, inv) ^ lambda[k]);
            if v == 0 {
                if found == l {
                    return Err(Error::Uncorrectable);
                }
                positions[found] = i;
                found += 1;
            }
        }
        if found != l {
            return Err(Error::Uncorrectable);
        }

        // Forney: e = X^(1 - base) * omega(X^-1) / lambda'(X^-1), omega = S * lambda mod x^ec_len.
        let mut omega = [0u8; 256];
        for k in 0..ec_len {
            for i in 0..=k.min(l) {
                omega[k] ^= self.mul(lambda[i], synd[k - i]);
            }
        }
        let mut fixes = [0u8; 128];
        for (f, &i) in fixes.iter_mut().zip(&positions[..l]) {
            let e = n - 1 - i;
            let inv = self.alpha(255 - e % 255);
            let om = (0..ec_len)
                .rev()
                .fold(0u8, |v, k| self.mul(v, inv) ^ omega[k]);
            // The formal derivative over GF(2) keeps the odd powers: sum lambda_k x^(k-1).
            let mut deriv = 0u8;
            let mut k = 1;
            while k <= l {
                deriv ^= self.mul(lambda[k], self.alpha((255 - e % 255) * (k - 1)));
                k += 2;
            }
            let value = self.div(om, deriv).ok_or(Error::Uncorrectable)?;
            *f = self.mul(self.alpha(e * (256 - self.base)), value);
        }
        for (&i, &f) in positions[..l].iter().zip(&fixes) {
            block[i] ^= f;
        }
        Ok(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Systematic encoder, test only: data followed by `ec` check codewords.
    #[allow(clippy::needless_range_loop)]
    fn encode(f: &Field, data: &[u8], ec: usize) -> Vec<u8> {
        let mut g = vec![1u8];
        for j in 0..ec {
            let r = f.alpha(f.base + j);
            let mut next = vec![0u8; g.len() + 1];
            for (i, &gi) in g.iter().enumerate() {
                next[i] ^= gi;
                next[i + 1] ^= f.mul(gi, r);
            }
            g = next;
        }
        let mut rem = data.to_vec();
        rem.resize(data.len() + ec, 0);
        for i in 0..data.len() {
            let c = rem[i];
            for (k, &gk) in g.iter().enumerate() {
                rem[i + k] ^= f.mul(gk, c);
            }
        }
        let mut out = data.to_vec();
        out.extend_from_slice(&rem[data.len()..]);
        out
    }

    #[test]
    fn iso_examples() {
        // ISO/IEC 18004 Annex I: "01234567" as 1-M.
        let qr = [
            16, 32, 12, 86, 97, 128, 236, 17, 236, 17, 236, 17, 236, 17, 236, 17,
        ];
        assert_eq!(
            encode(&QR, &qr, 10)[16..],
            [165, 36, 212, 193, 237, 54, 199, 135, 44, 85]
        );
        // ISO/IEC 16022: "123456" in a 10x10 symbol.
        assert_eq!(
            encode(&DATA_MATRIX, &[142, 164, 186], 5)[3..],
            [114, 25, 5, 88, 102]
        );
    }

    #[test]
    fn corrects_up_to_half_the_check_codewords() {
        let mut s = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for field in [&QR, &DATA_MATRIX] {
            for _ in 0..300 {
                let n = (next() % 254 + 2) as usize;
                let ec = (next() % (n as u64 - 1).min(68) + 1) as usize;
                let data: Vec<u8> = (0..n - ec).map(|_| next() as u8).collect();
                let good = encode(field, &data, ec);
                let mut block = good.clone();
                assert_eq!(field.correct(&mut block, ec), Ok(0));

                let errors = (next() % (ec as u64 / 2 + 1)) as usize;
                let mut hit = Vec::new();
                while hit.len() < errors {
                    let p = (next() % n as u64) as usize;
                    if !hit.contains(&p) {
                        hit.push(p);
                        block[p] ^= (next() % 255 + 1) as u8;
                    }
                }
                assert_eq!(field.correct(&mut block, ec), Ok(errors), "n {n} ec {ec}");
                assert_eq!(block, good);

                // Past the capacity: any result, but no panic.
                for _ in 0..ec {
                    let p = (next() % n as u64) as usize;
                    block[p] ^= next() as u8;
                }
                let _ = field.correct(&mut block, ec);
            }
        }
    }

    #[test]
    fn bad_arguments() {
        let mut b = [0u8; 256];
        assert_eq!(QR.correct(&mut b, 10), Err(Error::Uncorrectable));
        assert_eq!(QR.correct(&mut b[..10], 0), Err(Error::Uncorrectable));
        assert_eq!(QR.correct(&mut b[..10], 11), Err(Error::Uncorrectable));
    }
}
