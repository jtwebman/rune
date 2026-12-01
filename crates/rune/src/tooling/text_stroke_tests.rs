use super::*;
use crate::{Color, TextStyle};

use std::sync::atomic::{AtomicU8, Ordering};

/// 0 for no stroke, 1 under the fill, 2 over it, 3 under a transparent fill.
static ORDER: AtomicU8 = AtomicU8::new(0);

/// The middle row of a snapshot of a black "I" on gray at 2x, outlined in white as `order` asks.
fn middle_row(name: &str, order: u8) -> Vec<u8> {
    ORDER.store(order, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rune-text-stroke-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = dir.join(format!("{name}.png"));
    let spec = AppSpec::new("stroke", (80.0, 100.0), || ORDER.load(Ordering::Relaxed), |order: &u8, _| {
        let fill = if *order == 3 { Color::TRANSPARENT } else { Color::BLACK };
        let title = crate::text("I").font(TextStyle::new(64.0, 900.0)).color(fill);
        let title = match order {
            1 | 3 => title.text_outline(4.0, Color::WHITE),
            2 => title.text_outline_over(4.0, Color::WHITE),
            _ => title,
        };
        crate::el().w_full().h_full().fill(Color { r: 0.2, g: 0.2, b: 0.2, a: 1.0 }).child(title.absolute(20.0, 10.0))
    });
    headless(crate::App::new(spec), Args { snap: Some(snap.clone()), scale: Some(2.0), ..Default::default() });
    let img = image::open(&snap).unwrap().into_rgba8();
    std::fs::remove_file(snap).unwrap();
    let y = img.height() / 2;
    (0..img.width()).map(|x| img.get_pixel(x, y)[0]).collect()
}

#[test]
fn a_text_stroke_outlines_the_glyphs_under_or_over_their_fill() {
    if !crate::render::Gpu::test_adapter_available() { return; }
    let _turn = headless_run::test_turn();
    let plain = middle_row("plain", 0);
    let under = middle_row("under", 1);
    let over = middle_row("over", 2);
    let grey = plain[2];
    let stem: Vec<usize> = (0..plain.len()).filter(|&x| plain[x] < 16).collect();
    let (left, right) = (stem[0], *stem.last().unwrap());
    assert!(right - left > 12, "a stem {left}..{right} wide enough to hold the stroke inside it");
    let mid = (left + right) / 2;
    // 4 points at 2x is 8 px, 4 either side of the outline.
    assert_eq!((plain[left - 2], plain[right + 2]), (grey, grey), "no stroke without one");
    assert!(under[left - 2] > 240 && under[right + 2] > 240, "under: outside the outline is stroked");
    assert!(under[left + 2] < 16 && under[mid] < 16, "under: the fill covers the inner half");
    assert!(over[left + 2] > 240 && over[right - 2] > 240, "over: the inner half is stroked too");
    assert!(over[mid] < 16, "over: the stroke leaves the middle filled");
    assert_eq!((under[left - 8], over[left - 8]), (grey, grey), "nothing past the stroke");
}

#[test]
fn a_text_stroke_draws_alone_over_a_transparent_fill() {
    if !crate::render::Gpu::test_adapter_available() { return; }
    let _turn = headless_run::test_turn();
    let plain = middle_row("plain", 0);
    let hollow = middle_row("hollow", 3);
    let grey = plain[2];
    let stem: Vec<usize> = (0..plain.len()).filter(|&x| plain[x] < 16).collect();
    let (left, right) = (stem[0], *stem.last().unwrap());
    let mid = (left + right) / 2;
    assert!(hollow[left - 2] > 240 && hollow[left + 2] > 240, "both halves of the stroke show");
    assert!(hollow[right - 2] > 240 && hollow[right + 2] > 240, "on both sides of the stem");
    assert_eq!(hollow[mid], grey, "the backdrop shows through the empty fill");
}
