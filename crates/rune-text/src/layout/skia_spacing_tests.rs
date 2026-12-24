//! Letter spacing against Skia's paragraph (`SkParagraph`): once per glyph, so a Thai mark spaces
//! too, and none in a joined script's run such as Arabic. The widths are CanvasKit's for the same
//! fonts: Inter, then subsets of Android's Noto Naskh Arabic and Noto Sans Thai, at 20 px.

use rune_core::tok::{Family, TextStyle};

use crate::TextSystem;
use crate::fonts_tests::system_fonts::tests::register_test_font;

const INTER: &[u8] = include_bytes!("../../../rune/assets/Inter-Regular.ttf");
const PLEX: &[u8] = include_bytes!("../../../rune/assets/IBMPlexMono-Regular.ttf");
const NASKH: &[u8] = include_bytes!("skia_spacing_data/NotoNaskhArabic-Subset.ttf");
const THAI: &[u8] = include_bytes!("skia_spacing_data/NotoSansThai-Subset.ttf");

/// `(text, [width at spacing 0, 0.25, 2])` from CanvasKit 0.42's `Paragraph::getMaxIntrinsicWidth`.
const SKIA: [(&str, [f32; 3]); 5] = [
    ("مرحبا بالعالم", [89.111_33, 89.111_33, 89.111_33]),
    ("Hi مرحبا بالعالم", [114.443_36, 115.193_36, 120.443_36]),
    ("สวัสดีครับ", [83.408_2, 85.908_2, 103.408_2]),
    ("Hi สวัสดีครับ", [108.740_234, 111.990_234, 134.740_234]),
    ("Hi there", [74.218_75, 76.218_75, 90.218_75]),
];

#[test]
fn letter_spacing_matches_skia_per_glyph_and_skips_arabic() {
    let mut ts = TextSystem::new_local(&[INTER, PLEX], ("Inter", "IBM Plex Mono"));
    register_test_font(&mut ts, NASKH.to_vec());
    register_test_font(&mut ts, THAI.to_vec());
    let mut misses = Vec::new();
    for (text, widths) in SKIA {
        for (spacing, skia) in [0.0, 0.25, 2.0].into_iter().zip(widths) {
            let style = TextStyle::new(20.0, 400.0)
                .family(Family::Named("Inter, Noto Naskh Arabic, Noto Sans Thai"))
                .tracking(spacing);
            let ours = ts.layout_rich(text, &[], style, 1.0, None).full_width();
            if (ours - skia).abs() > 0.01 {
                misses.push(format!("{text:?} at {spacing}: {ours} against Skia's {skia}"));
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}
