//! Reed-Solomon error correction over GF(929), the prime field of PDF417 codewords.
//!
//! The generator polynomial has the roots 3^1 .. 3^k (k error correction codewords). Decoding is
//! Berlekamp-Massey with known erasures, a Chien search and Forney's formula, then a syndrome
//! check of the result so a miscorrection is reported as a failure.

const P: u32 = 929;
/// Most error correction codewords in a symbol (level 8).
pub(super) const MAX_EC: usize = 512;
/// One more than the highest degree of any polynomial below.
const LEN: usize = MAX_EC + 2;

/// EXP[i] = 3^i mod 929 for i in 0..928, and LOG its inverse.
const fn tables() -> ([u16; 929], [u16; 929]) {
    let mut exp = [0u16; 929];
    let mut log = [0u16; 929];
    let mut x = 1u32;
    let mut i = 0;
    while i < 928 {
        exp[i] = x as u16;
        log[x as usize] = i as u16;
        x = x * 3 % P;
        i += 1;
    }
    exp[928] = 1;
    (exp, log)
}

const TABLES: ([u16; 929], [u16; 929]) = tables();
static EXP: [u16; 929] = TABLES.0;
static LOG: [u16; 929] = TABLES.1;

fn mul(a: u32, b: u32) -> u32 {
    a * b % P
}

fn sub(a: u32, b: u32) -> u32 {
    (a + P - b) % P
}

/// 3^e for any e.
fn pow3(e: usize) -> u32 {
    u32::from(EXP[e % 928])
}

/// a^-1 for a != 0.
fn inv(a: u32) -> u32 {
    let l = usize::from(LOG[(a % P) as usize]);
    u32::from(EXP[(928 - l) % 928])
}

/// Evaluates `poly` (coefficient of x^i at index i) at `x`.
fn eval(poly: &[u32], x: u32) -> u32 {
    poly.iter().rev().fold(0, |acc, &c| (mul(acc, x) + c) % P)
}

/// Syndromes S_1..S_k of `cw` (first codeword is the highest power) in `s[1..=k]`. True if all
/// are zero.
fn syndromes(cw: &[u16], k: usize, s: &mut [u32; LEN]) -> bool {
    let mut clean = true;
    for (j, sj) in s.iter_mut().enumerate().take(k + 1).skip(1) {
        let x = pow3(j);
        *sj = cw
            .iter()
            .fold(0, |acc, &c| (mul(acc, x) + u32::from(c)) % P);
        clean &= *sj == 0;
    }
    clean
}

/// Corrects `cw` in place: the last `k` codewords are the error correction codewords and
/// `erasures` the indexes of codewords known to be unreadable. Returns the number of codewords
/// changed, or `None` if the errors are beyond what `k` can fix.
pub(super) fn correct(cw: &mut [u16], k: usize, erasures: &[usize]) -> Option<usize> {
    let n = cw.len();
    if n >= P as usize || k == 0 || k > MAX_EC || k > n || cw.iter().any(|&c| u32::from(c) >= P) {
        return None;
    }
    let mut s = [0u32; LEN];
    if syndromes(cw, k, &mut s) {
        return Some(0);
    }
    let v = erasures.len();
    if v > k || erasures.iter().any(|&e| e >= n) {
        return None;
    }

    // Erasure locator: prod (1 - X_i x), X_i = 3^(n-1-i).
    let mut lambda = [0u32; LEN];
    lambda[0] = 1;
    for (deg, &e) in erasures.iter().enumerate() {
        let x = pow3(n - 1 - e);
        let prev = lambda;
        for (i, li) in lambda.iter_mut().enumerate().take(deg + 2).skip(1) {
            *li = sub(*li, mul(x, prev[i - 1]));
        }
    }

    // Berlekamp-Massey started from the erasure locator.
    let mut b = lambda;
    let mut l = v;
    for r in v + 1..=k {
        let delta = lambda[..r]
            .iter()
            .enumerate()
            .fold(0, |acc, (j, &lj)| (acc + mul(lj, s[r - j])) % P);
        // b = x * b
        b.copy_within(0..LEN - 1, 1);
        b[0] = 0;
        if delta != 0 {
            let mut t = lambda;
            for (ti, &bi) in t.iter_mut().zip(b.iter()) {
                *ti = sub(*ti, mul(delta, bi));
            }
            if 2 * l < r + v {
                let di = inv(delta);
                for (bi, &li) in b.iter_mut().zip(lambda.iter()) {
                    *bi = mul(di, li);
                }
                l = r + v - l;
            }
            lambda = t;
        }
    }
    let deg = lambda.iter().rposition(|&c| c != 0).unwrap_or(0);
    if deg != l || deg == 0 || 2 * l > k + v {
        return None;
    }

    // Omega = S(x) * Lambda(x) mod x^k, with S(x) = sum S_{j+1} x^j.
    let mut omega = [0u32; LEN];
    for (i, o) in omega.iter_mut().enumerate().take(k) {
        *o = lambda[..=i.min(deg)]
            .iter()
            .enumerate()
            .fold(0, |acc, (j, &lj)| (acc + mul(lj, s[i - j + 1])) % P);
    }
    // Formal derivative of Lambda.
    let mut dl = [0u32; LEN];
    for (i, &li) in lambda.iter().enumerate().take(deg + 1).skip(1) {
        dl[i - 1] = mul(i as u32 % P, li);
    }

    let mut found = 0;
    for (p, c) in cw.iter_mut().enumerate() {
        let xinv = inv(pow3(n - 1 - p));
        if eval(&lambda[..=deg], xinv) != 0 {
            continue;
        }
        let den = eval(&dl[..deg], xinv);
        if den == 0 {
            return None;
        }
        let num = eval(&omega[..k], xinv);
        // c = r - e and e = -Omega / Lambda'.
        *c = ((u32::from(*c) + mul(num, inv(den))) % P) as u16;
        found += 1;
    }
    if found != deg || !syndromes(cw, k, &mut s) {
        return None;
    }
    Some(found)
}

#[cfg(test)]
pub(super) fn encode(data: &[u16], k: usize) -> Vec<u16> {
    // g(x) = prod (x - 3^i), i = 1..=k, highest power first.
    let mut g = vec![1u32];
    for i in 1..=k {
        let root = pow3(i);
        let mut next = vec![0u32; g.len() + 1];
        for (j, &c) in g.iter().enumerate() {
            next[j] = (next[j] + c) % P;
            next[j + 1] = sub(next[j + 1], mul(c, root));
        }
        g = next;
    }
    // Remainder of data * x^k divided by g.
    let mut rem: Vec<u32> = data.iter().map(|&d| u32::from(d)).collect();
    rem.extend(std::iter::repeat_n(0, k));
    for i in 0..data.len() {
        let c = rem[i];
        if c != 0 {
            for (j, &gj) in g.iter().enumerate() {
                rem[i + j] = sub(rem[i + j], mul(c, gj));
            }
        }
    }
    let mut out = data.to_vec();
    out.extend(rem[data.len()..].iter().map(|&r| ((P - r) % P) as u16));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
        /// `count` distinct indexes below `n`.
        fn positions(&mut self, n: usize, count: usize) -> Vec<usize> {
            let mut out: Vec<usize> = Vec::new();
            while out.len() < count {
                let p = self.next(n);
                if !out.contains(&p) {
                    out.push(p);
                }
            }
            out
        }
    }

    #[test]
    fn field_tables() {
        assert_eq!(pow3(1), 3);
        assert_eq!(pow3(928), 1);
        for a in 1..929 {
            assert_eq!(mul(a, inv(a)), 1, "{a}");
        }
    }

    #[test]
    fn encoded_has_zero_syndromes() {
        let cw = encode(&[5, 453, 178, 121, 239], 8);
        let mut s = [0; LEN];
        assert!(syndromes(&cw, 8, &mut s));
        let mut copy = cw.clone();
        assert_eq!(correct(&mut copy, 8, &[]), Some(0));
        assert_eq!(copy, cw);
    }

    #[test]
    fn corrects_random_errors_and_erasures() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for round in 0..300 {
            let k = 2 << rng.next(7);
            let data_len = 1 + rng.next(300);
            let data: Vec<u16> = (0..data_len).map(|_| rng.next(929) as u16).collect();
            let good = encode(&data, k);
            let n = good.len();
            let v = rng.next(k / 2 + 1);
            let e = rng.next((k - v) / 2 + 1);
            let pos = rng.positions(n, v + e);
            let mut bad = good.clone();
            for &p in &pos {
                bad[p] = ((usize::from(bad[p]) + 1 + rng.next(928)) % 929) as u16;
            }
            let fixed = correct(&mut bad, k, &pos[..v]);
            assert!(fixed.is_some(), "round {round}: k {k} n {n} v {v} e {e}");
            assert_eq!(bad, good, "round {round}");
        }
    }

    #[test]
    fn too_many_errors_fail_or_give_a_codeword() {
        let mut rng = Rng(77);
        for _ in 0..100 {
            let data: Vec<u16> = (0..40).map(|_| rng.next(929) as u16).collect();
            let good = encode(&data, 8);
            let mut bad = good.clone();
            for p in rng.positions(good.len(), 10) {
                bad[p] = (bad[p] + 1) % 929;
            }
            if correct(&mut bad, 8, &[]).is_some() {
                let mut s = [0; LEN];
                assert!(syndromes(&bad, 8, &mut s));
            }
        }
    }

    #[test]
    fn bad_input_is_rejected() {
        assert_eq!(correct(&mut [1, 2, 929], 2, &[]), None);
        assert_eq!(correct(&mut [1, 2], 3, &[]), None);
        assert_eq!(correct(&mut [0; 929], 2, &[]), None);
        assert_eq!(correct(&mut [1, 2, 3, 4], 2, &[9]), None);
    }
}
