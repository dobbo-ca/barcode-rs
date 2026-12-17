//! Decode-rate scoring on the ZXing blackbox images in tests/data/zxing.

use barcode::{Limits, Luma, Symbology};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Loads a PNG as 8-bit grey. Colour is weighted 299/587/114; a transparent pixel is white.
pub fn load_luma(path: &Path) -> (Vec<u8>, usize, usize) {
    let data = std::fs::read(path).unwrap();
    let cancel = AtomicBool::new(false);
    let (info, px) = png::decode(
        &data,
        png::Format::Eight,
        &png::Options::default(),
        &png::Limits::default(),
        &cancel,
    )
    .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    let (w, h) = (info.header.width as usize, info.header.height as usize);
    let ch = px.len() / (w * h);
    let luma = px
        .chunks_exact(ch)
        .map(|p| {
            let (v, a) = match ch {
                1 => (u32::from(p[0]), 255),
                2 => (u32::from(p[0]), u32::from(p[1])),
                3 => (rgb(p), 255),
                _ => (rgb(p), u32::from(p[3])),
            };
            // Composite on white.
            ((v * a + 255 * (255 - a)) / 255) as u8
        })
        .collect();
    (luma, w, h)
}

fn rgb(p: &[u8]) -> u32 {
    (299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2])) / 1000
}

/// Decodes every image of the given sets with `symbology` only and asserts that at least
/// `min_passed` of them give the expected text (`NAME.txt`) or bytes (`NAME.bin`).
/// Prints the failures and the score, so a CI log shows the rate.
pub fn score(sets: &[&str], symbology: Symbology, min_passed: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zxing");
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);
    let (mut total, mut passed) = (0, 0);
    for set in sets {
        let mut pngs: Vec<_> = std::fs::read_dir(root.join(set))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "png"))
            .collect();
        pngs.sort();
        for png in pngs {
            let txt = std::fs::read(png.with_extension("txt")).ok();
            let bin = std::fs::read(png.with_extension("bin")).ok();
            if txt.is_none() && bin.is_none() {
                continue;
            }
            total += 1;
            let (px, w, h) = load_luma(&png);
            let image = Luma::new(&px, w, h, w, &limits).unwrap();
            let found = barcode::decode(&image, &[symbology], &limits, &cancel).unwrap();
            let ok = found.iter().any(|b| match (&txt, &bin) {
                (Some(t), _) => b.text.as_bytes() == t.as_slice(),
                (None, Some(x)) => &b.bytes == x,
                (None, None) => false,
            });
            if ok {
                passed += 1;
            } else {
                println!("miss {set}/{}", png.file_name().unwrap().to_string_lossy());
            }
        }
    }
    println!("score {symbology:?}: {passed}/{total} (minimum {min_passed})");
    assert!(passed >= min_passed, "{passed}/{total} below {min_passed}");
}
