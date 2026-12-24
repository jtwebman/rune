//! Emoji fallback against Skia's paragraph (`SkParagraph`): a family list naming the CSS `emoji`
//! generic sends an emoji with text presentation that the families before it lack to the colour
//! emoji font, as Skia does; without it Rune keeps a text font's form. The widths are CanvasKit's
//! for Inter, then subsets of the Pixel's Noto Color Emoji and Noto Sans Symbols 2, at 20 px:
//! emoji font first for Skia's rule, Symbols 2 first for the text form.

use rune_core::tok::{Family, TextStyle};

use crate::TextSystem;
use crate::fonts_tests::system_fonts::tests::{glyph_signature, make_test_font, register_test_font};

const INTER: &[u8] = include_bytes!("../../../rune/assets/Inter-Regular.ttf");
const PLEX: &[u8] = include_bytes!("../../../rune/assets/IBMPlexMono-Regular.ttf");
const EMOJI: &[u8] = include_bytes!("skia_emoji_data/NotoColorEmoji-Subset.ttf");
const SYMBOLS: &[u8] = include_bytes!("skia_emoji_data/NotoSansSymbols2-Subset.ttf");

/// `(text, Skia's widths, the text form's widths)` at spacing 0, 0.25 and 2, from CanvasKit 0.42's
/// `Paragraph::getMaxIntrinsicWidth`. Inter has `♥ ↔ © ™ ★` and digits, not `☺ ♠`.
const SKIA: [(&str, [f32; 3], [f32; 3]); 4] = [
    ("Hi ☺ ♠", [80.761_72, 82.261_72, 92.761_72], [61.435_547, 62.935_547, 73.435_55]),
    ("♥ ↔ © ™ ★", [121.162_11, 123.412_11, 139.162_11], [121.162_11, 123.412_11, 139.162_11]),
    ("#1 ☺\u{FE0E} *", [66.972_66, 68.722_66, 80.972_66], [57.988_28, 59.488_28, 69.988_28]),
    ("café ★ ♥ → ✓ ☺", [172.470_7, 175.970_7, 200.470_7], [163.486_33, 166.986_33, 191.486_33]),
];

fn system() -> TextSystem {
    let mut ts = TextSystem::new_local(&[INTER, PLEX], ("Inter", "IBM Plex Mono"));
    register_test_font(&mut ts, SYMBOLS.to_vec());
    register_test_font(&mut ts, EMOJI.to_vec());
    ts.font_state.push_symbol_family_for_test("Noto Sans Symbols", false);
    ts.font_state.push_symbol_family_for_test("Noto Color Emoji", true);
    ts.font_state.fallbacks.asked.insert('\u{FE0F}');
    ts
}

#[test]
fn a_family_list_naming_emoji_falls_back_as_skia_and_the_default_keeps_the_text_form() {
    let mut ts = system();
    let mut misses = Vec::new();
    for (text, skia, text_form) in SKIA {
        for (i, spacing) in [0.0, 0.25, 2.0].into_iter().enumerate() {
            for (family, want) in [("Inter, emoji", skia[i]), ("Inter", text_form[i])] {
                let style = TextStyle::new(20.0, 400.0).family(Family::Named(family)).tracking(spacing);
                let ours = ts.layout_rich(text, &[], style, 1.0, None).full_width();
                if (ours - want).abs() > 0.01 {
                    misses.push(format!("{family:?} {text:?} at {spacing}: {ours} against {want}"));
                }
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

#[test]
fn digits_hash_star_and_spaces_stay_text_and_a_face_still_loading_keeps_the_text_form() {
    let mut ts = system();
    register_test_font(&mut ts, make_test_font("Letters Only", &['a', 'b'], false));
    let style = TextStyle::new(20.0, 400.0);
    let (glyphs, _, _) =
        glyph_signature(&mut ts, "a1 #*b ☺", &[], style.family(Family::Named("\"Letters Only\", emoji")));
    let emoji: Vec<_> = glyphs.iter().filter(|(f, _)| f == "Noto Color Emoji").collect();
    assert_eq!(emoji.len(), 1, "only ☺ takes the emoji font: {glyphs:?}");
    let (loading, _, _) = glyph_signature(&mut ts, "a ☺", &[], style.family(Family::Named("\"Not Here Yet\", emoji")));
    assert!(
        loading.iter().any(|(f, _)| f == "Noto Sans Symbols") && !loading.iter().any(|(f, _)| f == "Noto Color Emoji"),
        "a face not registered yet keeps ☺'s text form: {loading:?}"
    );
}
