//! `max_threads` changes the speed of `decode`, never its result.

#[allow(dead_code)] // `score` is not used here.
mod common;

use barcode::{Limits, Luma, Symbology};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[test]
fn one_thread_and_many_give_the_same_result() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zxing");
    let cancel = AtomicBool::new(false);
    let one = Limits {
        max_threads: 1,
        ..Limits::default()
    };
    let many = Limits {
        max_threads: 8,
        ..Limits::default()
    };
    let default = Limits::default();
    let mut found = 0;
    for set in ["qrcode-1", "datamatrix-1", "pdf417-1", "code128-1", "itf-1"] {
        let mut pngs: Vec<_> = std::fs::read_dir(root.join(set))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "png"))
            .collect();
        pngs.sort();
        for png in &pngs[..3] {
            let (px, w, h) = common::load_luma(png);
            let image = Luma::new(&px, w, h, w, &default).unwrap();
            let a = barcode::decode(&image, &Symbology::ALL, &one, &cancel).unwrap();
            let b = barcode::decode(&image, &Symbology::ALL, &many, &cancel).unwrap();
            let c = barcode::decode(&image, &Symbology::ALL, &default, &cancel).unwrap();
            assert_eq!(a, b, "{}", png.display());
            assert_eq!(a, c, "{}", png.display());
            found += a.len();
        }
    }
    assert!(found >= 10, "only {found} symbols in 15 images");
}

#[test]
fn cancel_with_threads_gives_cancelled() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/zxing");
    let (px, w, h) = common::load_luma(&root.join("qrcode-1/1.png"));
    let limits = Limits {
        max_threads: 4,
        ..Limits::default()
    };
    let image = Luma::new(&px, w, h, w, &limits).unwrap();
    let cancel = AtomicBool::new(true);
    assert_eq!(
        barcode::decode(&image, &Symbology::ALL, &limits, &cancel),
        Err(barcode::Error::Cancelled)
    );
}
