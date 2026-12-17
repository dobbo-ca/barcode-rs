//! Data codewords to message bytes: text, byte and numeric compaction, ECI and the Macro PDF417
//! control block. Follows ZXing's DecodedBitStreamParser so the text matches its output.

const TEXT_LATCH: u16 = 900;
const BYTE_LATCH: u16 = 901;
const NUMERIC_LATCH: u16 = 902;
const BYTE_LATCH_6: u16 = 924;
const ECI_USER_DEFINED: u16 = 925;
const ECI_GENERAL_PURPOSE: u16 = 926;
const ECI_CHARSET: u16 = 927;
const MACRO_BLOCK: u16 = 928;
const MACRO_OPTIONAL_FIELD: u16 = 923;
const MACRO_TERMINATOR: u16 = 922;
const SHIFT_TO_BYTE: u16 = 913;
const MAX_NUMERIC_CODEWORDS: usize = 15;

const PUNCT: &[u8; 29] = b";<>@[\\]_`~!\r\t,:\n-.$/\"|*()?{}'";
const MIXED: &[u8; 25] = b"0123456789&\r\t,:#-.$/+%*=^";

/// A decoded message: the bytes and, for each ECI, the byte offset where it starts.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Message {
    pub(super) bytes: Vec<u8>,
    pub(super) ecis: Vec<(usize, u16)>,
}

impl Message {
    /// The text: ISO-8859-1 by default, or the character set each ECI selects (UTF-8, UTF-16BE
    /// and ASCII are mapped; any other ECI is read as ISO-8859-1).
    pub(super) fn text(&self) -> String {
        let mut out = String::new();
        let mut start = 0;
        let mut eci = 3;
        for &(at, next) in self.ecis.iter().chain(&[(self.bytes.len(), 0)]) {
            let seg = self.bytes.get(start..at).unwrap_or_default();
            match eci {
                26 => out.push_str(&String::from_utf8_lossy(seg)),
                25 => out.extend(
                    char::decode_utf16(
                        seg.chunks(2)
                            .map(|c| (u16::from(c[0]) << 8) | u16::from(*c.get(1).unwrap_or(&0))),
                    )
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                ),
                _ => out.extend(seg.iter().map(|&b| char::from(b))),
            }
            start = at;
            eci = next;
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Alpha,
    Lower,
    Mixed,
    Punct,
    AlphaShift,
    PunctShift,
}

/// Decodes the data codewords; `cw[0]` is the symbol length descriptor. `None` on a malformed
/// stream.
pub(super) fn decode(cw: &[u16]) -> Option<Message> {
    let count = usize::from(*cw.first()?);
    if count < 1 || count > cw.len() || cw[..count].iter().any(|&c| c >= 929) {
        return None;
    }
    let cw = &cw[..count];
    let mut out = Message::default();
    let mut file_id = false;
    let mut i = text(cw, 1, &mut out)?;
    while i < count {
        let code = cw[i];
        i += 1;
        i = match code {
            TEXT_LATCH => text(cw, i, &mut out)?,
            BYTE_LATCH | BYTE_LATCH_6 => byte(code, cw, i, &mut out)?,
            SHIFT_TO_BYTE => {
                let b = u8::try_from(*cw.get(i)?).ok()?;
                out.bytes.push(b);
                i + 1
            }
            NUMERIC_LATCH => numeric(cw, i, &mut out)?,
            ECI_CHARSET | ECI_GENERAL_PURPOSE | ECI_USER_DEFINED => eci(code, cw, i, &mut out)?,
            MACRO_BLOCK => {
                file_id = true;
                macro_block(cw, i)?
            }
            MACRO_OPTIONAL_FIELD | MACRO_TERMINATOR => return None,
            _ => text(cw, i - 1, &mut out)?,
        };
    }
    if out.bytes.is_empty() && !file_id {
        return None;
    }
    Some(out)
}

fn is_eci(code: u16) -> bool {
    matches!(code, ECI_CHARSET | ECI_GENERAL_PURPOSE | ECI_USER_DEFINED)
}

fn eci(code: u16, cw: &[u16], i: usize, out: &mut Message) -> Option<usize> {
    match code {
        ECI_CHARSET => {
            let v = *cw.get(i)?;
            // An ECI number is below 900 (ZXing knows no value above).
            if v >= TEXT_LATCH {
                return None;
            }
            out.ecis.push((out.bytes.len(), v));
            Some(i + 1)
        }
        ECI_GENERAL_PURPOSE => {
            if *cw.get(i)? >= TEXT_LATCH || *cw.get(i + 1)? >= TEXT_LATCH {
                return None;
            }
            Some(i + 2)
        }
        _ => {
            if *cw.get(i)? >= TEXT_LATCH {
                return None;
            }
            Some(i + 1)
        }
    }
}

/// The Macro PDF417 control block after its 928 codeword: segment index, file id and optional
/// fields. They are checked and skipped; the message does not include them.
fn macro_block(cw: &[u16], mut i: usize) -> Option<usize> {
    let seg = cw.get(i..i + 2)?;
    if seg.iter().any(|&c| c >= TEXT_LATCH) {
        return None;
    }
    let mut digits = Vec::new();
    base900_to_base10(seg, &mut digits)?;
    i += 2;
    let id_start = i;
    while i < cw.len() && cw[i] < TEXT_LATCH {
        i += 1;
    }
    if i == id_start {
        return None;
    }
    let mut scratch = Message::default();
    while i < cw.len() {
        match cw[i] {
            MACRO_OPTIONAL_FIELD => {
                i += 1;
                let field = *cw.get(i)?;
                scratch.bytes.clear();
                i = match field {
                    0 | 3 | 4 => text(cw, i + 1, &mut scratch)?,
                    1 | 2 | 5 | 6 => {
                        let next = numeric(cw, i + 1, &mut scratch)?;
                        if scratch.bytes.is_empty() || scratch.bytes.len() > 18 {
                            return None;
                        }
                        next
                    }
                    _ => return None,
                };
            }
            MACRO_TERMINATOR => {
                i += 1;
                i = pad(cw, i)?;
            }
            TEXT_LATCH => i = pad(cw, i)?,
            _ => return None,
        }
    }
    Some(i)
}

fn pad(cw: &[u16], i: usize) -> Option<usize> {
    if cw[i.min(cw.len())..].iter().any(|&c| c != TEXT_LATCH) {
        return None;
    }
    Some(cw.len().max(i))
}

fn text(cw: &[u16], mut i: usize, out: &mut Message) -> Option<usize> {
    // Two sub-mode values per codeword, at most 928 codewords.
    let mut data = [0u16; 2 * 929];
    let mut bytes = [0u8; 2 * 929];
    let mut n = 0;
    let mut mode = Mode::Alpha;
    while i < cw.len() {
        let code = cw[i];
        i += 1;
        if code < TEXT_LATCH {
            data[n] = code / 30;
            data[n + 1] = code % 30;
            n += 2;
            continue;
        }
        match code {
            TEXT_LATCH => {
                data[n] = TEXT_LATCH;
                n += 1;
            }
            BYTE_LATCH | BYTE_LATCH_6 | NUMERIC_LATCH | MACRO_BLOCK | MACRO_OPTIONAL_FIELD
            | MACRO_TERMINATOR => {
                i -= 1;
                break;
            }
            SHIFT_TO_BYTE => {
                data[n] = SHIFT_TO_BYTE;
                bytes[n] = u8::try_from(*cw.get(i)?).ok()?;
                i += 1;
                n += 1;
            }
            ECI_CHARSET | ECI_GENERAL_PURPOSE | ECI_USER_DEFINED => {
                mode = text_runs(&data[..n], &bytes[..n], &mut out.bytes, mode);
                i = eci(code, cw, i, out)?;
                n = 0;
            }
            _ => {}
        }
    }
    text_runs(&data[..n], &bytes[..n], &mut out.bytes, mode);
    Some(i)
}

/// Sub-mode values to characters. Returns the latched mode.
fn text_runs(data: &[u16], bytes: &[u8], out: &mut Vec<u8>, start: Mode) -> Mode {
    let (mut mode, mut prior, mut latched) = (start, start, start);
    for (&v, &b) in data.iter().zip(bytes) {
        let mut ch = 0u8;
        if v == SHIFT_TO_BYTE {
            out.push(b);
            if matches!(mode, Mode::AlphaShift | Mode::PunctShift) {
                mode = prior;
            }
            continue;
        }
        let next = match mode {
            Mode::Alpha | Mode::Lower | Mode::AlphaShift => {
                let shift = mode == Mode::AlphaShift;
                if shift {
                    mode = prior;
                }
                match v {
                    0..26 => {
                        let base = if mode == Mode::Lower && !shift {
                            b'a'
                        } else {
                            b'A'
                        };
                        ch = base + v as u8;
                        None
                    }
                    26 => {
                        ch = b' ';
                        None
                    }
                    27 if shift => None,
                    27 if mode == Mode::Alpha => Some(Mode::Lower),
                    27 => {
                        prior = mode;
                        mode = Mode::AlphaShift;
                        None
                    }
                    28 if !shift => Some(Mode::Mixed),
                    29 if !shift => {
                        prior = mode;
                        mode = Mode::PunctShift;
                        None
                    }
                    TEXT_LATCH => Some(Mode::Alpha),
                    _ => None,
                }
            }
            Mode::Mixed => match v {
                0..25 => {
                    ch = MIXED[usize::from(v)];
                    None
                }
                25 => Some(Mode::Punct),
                26 => {
                    ch = b' ';
                    None
                }
                27 => Some(Mode::Lower),
                28 | TEXT_LATCH => Some(Mode::Alpha),
                29 => {
                    prior = mode;
                    mode = Mode::PunctShift;
                    None
                }
                _ => None,
            },
            Mode::Punct | Mode::PunctShift => {
                if mode == Mode::PunctShift {
                    mode = prior;
                }
                match v {
                    0..29 => {
                        ch = PUNCT[usize::from(v)];
                        None
                    }
                    29 | TEXT_LATCH => Some(Mode::Alpha),
                    _ => None,
                }
            }
        };
        if let Some(m) = next {
            mode = m;
            latched = m;
        }
        if ch != 0 {
            out.push(ch);
        }
    }
    latched
}

fn byte(mode: u16, cw: &[u16], mut i: usize, out: &mut Message) -> Option<usize> {
    let n = cw.len();
    loop {
        while i < n && is_eci(cw[i]) {
            let code = cw[i];
            i = eci(code, cw, i + 1, out)?;
        }
        if i >= n || cw[i] >= TEXT_LATCH {
            return Some(i);
        }
        let mut value = 0u64;
        let mut count = 0;
        loop {
            value = 900 * value + u64::from(cw[i]);
            i += 1;
            count += 1;
            if count == 5 || i >= n || cw[i] >= TEXT_LATCH {
                break;
            }
        }
        if count == 5 && (mode == BYTE_LATCH_6 || (i < n && cw[i] < TEXT_LATCH)) {
            for k in (0..6).rev() {
                out.bytes.push((value >> (8 * k)) as u8);
            }
        } else {
            i -= count;
            while i < n {
                let code = cw[i];
                i += 1;
                if code < TEXT_LATCH {
                    out.bytes.push(u8::try_from(code).ok()?);
                } else if is_eci(code) {
                    i = eci(code, cw, i, out)?;
                } else {
                    return Some(i - 1);
                }
            }
            return Some(i);
        }
    }
}

/// Numeric compaction: the digits as ASCII.
fn numeric(cw: &[u16], mut i: usize, out: &mut Message) -> Option<usize> {
    let mut group = [0u16; MAX_NUMERIC_CODEWORDS];
    let mut count = 0;
    while i < cw.len() {
        let code = cw[i];
        i += 1;
        if code < TEXT_LATCH {
            group[count] = code;
            count += 1;
            if count == MAX_NUMERIC_CODEWORDS {
                base900_to_base10(&group, &mut out.bytes)?;
                count = 0;
            }
            continue;
        }
        if count > 0 {
            base900_to_base10(&group[..count], &mut out.bytes)?;
            count = 0;
        }
        if code == NUMERIC_LATCH {
            continue;
        }
        if is_eci(code) {
            i = eci(code, cw, i, out)?;
        } else {
            i -= 1;
            break;
        }
    }
    if count > 0 {
        base900_to_base10(&group[..count], &mut out.bytes)?;
    }
    Some(i)
}

/// Appends the decimal digits of a base-900 number whose leading decimal digit must be the 1
/// the encoder put in front; that 1 is dropped.
fn base900_to_base10(cw: &[u16], out: &mut Vec<u8>) -> Option<()> {
    // 900^15 < 10^45: little-endian decimal digits.
    let mut d = [0u8; 48];
    for &c in cw {
        let mut carry = u32::from(c);
        for x in d.iter_mut() {
            let v = u32::from(*x) * 900 + carry;
            *x = (v % 10) as u8;
            carry = v / 10;
        }
    }
    let top = d.iter().rposition(|&x| x != 0)?;
    if d[top] != 1 {
        return None;
    }
    out.extend(d[..top].iter().rev().map(|&x| b'0' + x));
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cw: &[u16]) -> Option<Message> {
        let mut all = vec![cw.len() as u16 + 1];
        all.extend_from_slice(cw);
        decode(&all)
    }

    fn text_of(cw: &[u16]) -> String {
        run(cw).unwrap().text()
    }

    /// Text compaction values, two per codeword (29 pads an odd count).
    fn tc(values: &[u16]) -> Vec<u16> {
        values
            .chunks(2)
            .map(|p| p[0] * 30 + p.get(1).copied().unwrap_or(29))
            .collect()
    }

    #[test]
    fn text_sub_modes() {
        // "Ab1 ;x": A, ll, b, ml, 1, sp, ps ;, ll? (mixed->lower 27), x
        let cw = tc(&[0, 27, 1, 28, 1, 26, 29, 0, 27, 23]);
        assert_eq!(text_of(&cw), "Ab1 ;x");
        // Alpha shift from lower, punct latch from mixed and back to alpha.
        let cw = tc(&[27, 0, 27, 1, 2, 28, 25, 3, 29, 3]);
        assert_eq!(text_of(&cw), "aBc@D");
        // A codeword of 900 inside text resets to alpha.
        let mut cw = tc(&[27, 0]);
        cw.push(TEXT_LATCH);
        cw.extend(tc(&[0, 29]));
        assert_eq!(text_of(&cw), "aA");
    }

    #[test]
    fn byte_shift_in_text() {
        let mut cw = tc(&[7, 8]);
        cw.extend([SHIFT_TO_BYTE, 0xe9]);
        cw.extend(tc(&[9, 29]));
        let m = run(&cw).unwrap();
        assert_eq!(m.bytes, b"HI\xe9J");
        assert_eq!(m.text(), "HI\u{e9}J");
    }

    #[test]
    fn byte_compaction() {
        // 6 bytes in 5 codewords, then 2 single bytes (901).
        let v: u64 = 0x0102_0304_0506;
        let group: Vec<u16> = (0..5)
            .rev()
            .map(|k| (v / 900u64.pow(k) % 900) as u16)
            .collect();
        let mut cw = vec![BYTE_LATCH];
        cw.extend(&group);
        cw.extend([0x41, 0xff]);
        assert_eq!(run(&cw).unwrap().bytes, [1, 2, 3, 4, 5, 6, 0x41, 0xff]);
        // 924: a final group of 5 codewords is 6 bytes.
        let mut cw = vec![BYTE_LATCH_6];
        cw.extend(group);
        assert_eq!(run(&cw).unwrap().bytes, [1, 2, 3, 4, 5, 6]);
        // 901 with exactly 5 codewords left: single bytes.
        assert_eq!(
            run(&[BYTE_LATCH, 1, 2, 3, 4, 5]).unwrap().bytes,
            [1, 2, 3, 4, 5]
        );
        assert_eq!(run(&[BYTE_LATCH, 256]), None);
    }

    #[test]
    fn numeric_compaction() {
        // ISO/IEC 15438 example: 000213298174000.
        let m = run(&[NUMERIC_LATCH, 1, 624, 434, 632, 282, 200]).unwrap();
        assert_eq!(m.text(), "000213298174000");
        // No leading 1: malformed.
        assert_eq!(run(&[NUMERIC_LATCH, 0, 5]), None);
        // Back to text.
        let mut cw = vec![NUMERIC_LATCH, 1, 624, 434, 632, 282, 200, TEXT_LATCH];
        cw.extend(tc(&[0, 29]));
        assert_eq!(text_of(&cw), "000213298174000A");
    }

    #[test]
    fn eci_selects_charset() {
        let mut cw = vec![ECI_CHARSET, 26, BYTE_LATCH, 0xc3, 0xa9];
        assert_eq!(text_of(&cw), "\u{e9}");
        cw[1] = 3;
        assert_eq!(text_of(&cw), "\u{c3}\u{a9}");
        let m = run(&[BYTE_LATCH, 0x41, ECI_CHARSET, 26, 0xc3, 0xa9]).unwrap();
        assert_eq!(m.ecis, [(1, 26)]);
        assert_eq!(m.text(), "A\u{e9}");
        assert_eq!(run(&[ECI_CHARSET]), None);
    }

    #[test]
    fn macro_control_block() {
        // Segment 0 (digits "1" + "00000"), file id 17 53, file name "AB", terminator.
        let seg = [111, 100];
        let mut cw = tc(&[0, 1]);
        cw.push(MACRO_BLOCK);
        cw.extend(seg);
        cw.extend([17, 53, MACRO_OPTIONAL_FIELD, 0]);
        cw.extend(tc(&[0, 1]));
        cw.extend([MACRO_OPTIONAL_FIELD, 1, 15]);
        cw.push(MACRO_TERMINATOR);
        assert_eq!(text_of(&cw), "AB");
        // A control block alone is a valid (empty) segment.
        let mut cw = vec![MACRO_BLOCK, 111, 100, 17];
        assert_eq!(text_of(&cw), "");
        // Without a file id it is not.
        cw.pop();
        assert_eq!(run(&cw), None);
        assert_eq!(run(&[MACRO_TERMINATOR]), None);
    }

    #[test]
    fn length_descriptor_is_checked() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[0, 1]), None);
        assert_eq!(decode(&[3, 1]), None);
        // Codewords past the length descriptor are padding and ignored.
        assert_eq!(decode(&[2, 1, 5, 5]).unwrap().text(), "AB");
    }
}
