//! A scroll moves cards whose rounded clip, rect clips and scaled children sit inside the
//! scrolled content: what each card's subtree inherits moves with it, so a clean subtree is
//! reused by shifting last frame's paint, and the copy is bit-for-bit what a fresh paint draws.

#[allow(unused_imports)]
use crate::runtime::paint::PaintSlotExt as _;
use super::*;
use crate::{Color, Cx, El, Env, Runtime, ScrollSpec, TextStyle, col, el, text};

#[derive(Default)]
struct State {
    tick: u32,
}

fn rgb(r: f32, g: f32, b: f32) -> Color {
    Color { r, g, b, a: 1.0 }
}

fn card(p: usize, tick: u32) -> El {
    let placed = |content: El| el().absolute(0.0, 0.0).size(320.0, 480.0).center().child(content);
    let region = el()
        .key(format!("region-{p}"))
        .absolute(0.0, 0.0)
        .size(320.0, 480.0)
        .clip_rounded(0.0)
        .child(el().key(format!("ground-{p}")).size(320.0, 480.0).fill(rgb(0.2, 0.3, 0.5)))
        .child(placed(
            el().key(format!("scaled-{p}"))
                .size(120.0, 60.0)
                .fill(rgb(0.9, 0.6, 0.2))
                .scale(1.37)
                .offset(20.37, -40.25)
                .child(text(format!("scaled {p}")).font(TextStyle::new(14.0, 400.0))),
        ))
        .child(placed(
            el().key(format!("framed-{p}"))
                .size(160.0, 80.0)
                .clip_rounded(0.0)
                .offset(0.0, 90.0)
                .child(el().size(200.0, 100.0).fill(rgb(0.3, 0.8, 0.4)))
                .child(text(format!("clipped {p}")).font(TextStyle::new(16.0, 600.0))),
        ))
        .child(
            el().key(format!("ticking-{p}"))
                .absolute(10.0, 10.0)
                .size(20.0, 20.0)
                .fill(rgb(0.1 * (tick % 8) as f32, 0.2, 0.2)),
        );
    el().key(format!("card-{p}"))
        .size(320.0, 480.0)
        .radius(16.0)
        .clip_rounded(16.0)
        .child(el().size(320.0, 480.0).fill(rgb(0.0, 0.0, 0.0)).clip_rounded(0.0).child(region))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let mut pages = col().key("pager").size(360.0, 560.0).scroll(ScrollSpec::default());
    for p in 0..20 {
        pages = pages.child(
            el().key(format!("page-{p}"))
                .size(360.0, 560.0)
                .pt(40.0)
                .pl(20.0)
                .clip_rounded(0.0)
                .child(card(p, s.tick)),
        );
    }
    pages
}

fn assert_bit_exact(copy: &Runtime<State>, fresh: &Runtime<State>, label: &str) {
    assert_eq!(
        bytemuck::cast_slice::<Instance, u8>(&copy.instances),
        bytemuck::cast_slice::<Instance, u8>(&fresh.instances),
        "{label}: instances are not byte-identical"
    );
    assert_eq!(copy.hit.hits, fresh.hit.hits, "{label}: hits differ");
    if let Some(i) = (0..copy.paint.drawn.len()).find(|&i| copy.paint.drawn[i] != fresh.paint.drawn[i]) {
        panic!("{label}: drawn rects differ at {:?}: {:?} vs {:?}", copy.tree.node(i).path, copy.paint.drawn[i], fresh.paint.drawn[i]);
    }
    assert_eq!(copy.paint.drawn, fresh.paint.drawn, "{label}: drawn rects differ");
}

#[test]
fn cards_under_a_moving_rounded_clip_rect_clip_and_scale_are_reused_while_scrolling() {
    let _spatial = rune_runtime::runtime::paint::spatial::guard_spatial_nodes_for_test(false);
    // Page 15 starts past 8,192 pt, where non-pow2 scales take the compensated deep-scroll path.
    for (scale, top) in [(1.0f32, 0usize), (2.0, 0), (2.625, 0), (2.625, 15), (1.0, 15)] {
        let size = (360.0, 560.0);
        let mut strict = Runtime::new(State::default(), view, size, Env::new(true, scale));
        let mut copy = Runtime::new(State::default(), view, size, Env::new(true, scale));
        let mut fresh = Runtime::new(State::default(), view, size, Env::new(true, scale));
        strict.set_paint_keep_strict(true);
        let start = top as f32 * 560.0;
        for r in [&mut strict, &mut copy, &mut fresh] {
            r.frame(0.0);
            r.update_if(|_, tx| {
                tx.scroll_to_instant("pager", 0.0, start);
                true
            });
            r.frame(1.0);
            r.frame(1.0 / 60.0);
        }
        copy.paint.keep.or_insert().force_copy = true;
        let (mut kept, mut text_kept, mut text_seen) = (Vec::new(), 0usize, 0usize);
        for (step, y) in (1..=40).map(|k| start + k as f32 * 10.375).enumerate() {
            for r in [&mut strict, &mut copy, &mut fresh] {
                r.update_if(|s, tx| {
                    s.tick += 1;
                    tx.scroll_to_instant("pager", 0.0, y);
                    true
                });
            }
            strict.frame(1.0 / 60.0);
            copy.frame(1.0 / 60.0);
            fresh.paint.keep.or_insert().off_once = true;
            fresh.frame(1.0 / 60.0);
            let label = format!("scale={scale} top={top} step={step}");
            assert_eq!(strict.paint_keep_mismatches(), 0, "{label}: verify mismatch");
            assert_bit_exact(&copy, &fresh, &label);
            kept.push(copy.paint.keep.or_init().last_kept);
            // The text under the two top cards' scales and inside their rect clips, on screen.
            // `strict` verifies every copy against fresh paint; `verify` names the roots it copied.
            for key in ["scaled", "framed"].into_iter().flat_map(|k| [format!("{k}-{top}"), format!("{k}-{}", top + 1)]) {
                let i = strict.tree.find_slot(|n| n.key.as_deref() == Some(key.as_str())).expect("keyed node");
                let t = if key.starts_with("framed") { i + 2 } else { i + 1 };
                assert!(strict.tree.node(t).text().is_some(), "{key}: text slot");
                // Text near a viewport edge repaints (its line culling and the edge's own guards).
                let [_, y, _, h] = strict.paint.drawn[t];
                if y < 40.0 || y + h > 560.0 - 40.0 {
                    continue;
                }
                let verify = &strict.paint.keep.or_init().verify;
                let mut up = Some(t);
                let mut reused = false;
                while let Some(j) = up {
                    reused |= verify[j] != NONE;
                    up = strict.tree.node(j).parent();
                }
                text_seen += 1;
                text_kept += usize::from(reused);
            }
        }
        let nodes = copy.tree.slot_cap();
        eprintln!("scale={scale} top={top}: {nodes} nodes, kept per frame {kept:?}, texts kept {text_kept} of {text_seen}");
        // Past 8,192 pt at a non-pow2 scale a scaled subtree repaints (`shift::plan`); the copies
        // still made there are checked bit for bit above.
        let deep = top > 0 && scale.fract() != 0.0;
        assert!(deep || (text_seen > 0 && text_kept * 10 >= text_seen * 9), "scale={scale} top={top}: texts kept {text_kept} of {text_seen}");
    }
}
