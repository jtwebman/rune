use super::*;
use swash::zeno::Point;

/// A closed square from `(a, a)` to `(b, b)`, in device px.
fn square(a: f32, b: f32) -> Vec<Command> {
    vec![
        Command::MoveTo(Point::new(a, a)),
        Command::LineTo(Point::new(b, a)),
        Command::LineTo(Point::new(b, b)),
        Command::LineTo(Point::new(a, b)),
        Command::Close,
    ]
}

fn cover(commands: Vec<Command>, width: f32) -> Option<(Vec<u8>, Placement)> {
    stroke_cover(commands.into_iter(), width, |p| (p.x, p.y))
}

#[test]
fn a_stroke_straddles_the_outline_and_leaves_the_inside_empty() {
    let (mask, at) = cover(square(2.0, 12.0), 2.0).expect("covered");
    // Half the width either side of the outline: 1..13.
    assert_eq!((at.left, at.top, at.width, at.height), (1, -1, 12, 12));
    let px = |x: usize, y: usize| mask[y * 12 + x];
    for y in 2..10 {
        assert_eq!([px(0, y), px(1, y)], [255, 255], "left band, row {y}");
        assert_eq!([px(10, y), px(11, y)], [255, 255], "right band, row {y}");
        for x in 2..10 {
            assert_eq!(px(x, y), 0, "inside at ({x}, {y})");
        }
    }
}

#[test]
fn corners_are_mitered_as_a_stroke_paint_joins_them() {
    let (mask, _) = cover(square(2.0, 12.0), 2.0).expect("covered");
    // A round join would leave a quarter disc (about 200) in each outer corner pixel.
    for (x, y) in [(0, 0), (11, 0), (0, 11), (11, 11)] {
        assert_eq!(mask[y * 12 + x], 255, "corner ({x}, {y})");
    }
}

#[test]
fn a_half_pixel_edge_covers_half() {
    let (mask, at) = cover(square(2.5, 12.5), 2.0).expect("covered");
    assert_eq!((at.left, at.width), (1, 13));
    let row = 6 * at.width as usize;
    // The band runs 1.5..3.5: half of pixel 1, all of 2, half of 3.
    let (a, b, c) = (mask[row], mask[row + 1], mask[row + 2]);
    assert!((120..=136).contains(&a) && b == 255 && (120..=136).contains(&c), "{a} {b} {c}");
}

#[test]
fn no_width_covers_nothing() {
    for w in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(cover(square(2.0, 12.0), w).is_none(), "width {w}");
    }
}
