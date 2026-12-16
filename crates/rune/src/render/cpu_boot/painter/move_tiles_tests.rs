use super::parallel_waves;

#[test]
fn one_thread_and_short_shifts_stay_sequential() {
    assert!(!parallel_waves((3840, 2160), 63, 12));
    assert!(!parallel_waves((3840, 2160), 160, 1));
    assert!(parallel_waves((3840, 2160), 64, 12));
}

#[cfg(target_os = "windows")]
#[test]
fn windows_wave_work_scales_with_width_height_and_thread_count() {
    assert!(!parallel_waves((1366, 900), 64, 12));
    assert!(parallel_waves((1366, 900), 64, 4));
    assert!(!parallel_waves((1366, 900), 160, 12));
    assert!(parallel_waves((1366, 900), 192, 12));
    // Only 40 destination rows remain for this shift.
    assert!(!parallel_waves((1366, 900), 860, 12));
    assert!(!parallel_waves((2047, 1024), 64, 12));
    assert!(parallel_waves((2048, 1024), 64, 12));
    assert!(!parallel_waves((1535, 1024), 160, 12));
    assert!(parallel_waves((1536, 1024), 160, 12));
}

#[cfg(not(target_os = "windows"))]
#[test]
fn other_platforms_keep_the_row_threshold() {
    assert!(parallel_waves((680, 760), 64, 12));
}

#[test]
fn vertical_copy_matches_source_on_both_sides_of_the_wave_budget() {
    use super::{TILE_H, TILE_W, Target, move_tiles, raster};
    let size = (640u32, 384u32);
    let shift = 160u32;
    let cols = size.0.div_ceil(TILE_W);
    let width = size.0 as usize * 4;
    let stride = width + 48;
    let len = stride * (size.1 as usize - 1) + width;
    let source: Vec<_> = (0..len).map(|i| ((i ^ (i >> 9)) & 255) as u8).collect();
    for dy in [shift as i32, -(shift as i32)] {
        let mut expected = source.clone();
        let mut clean = vec![false; (cols * size.1.div_ceil(TILE_H)) as usize];
        for y in 0..size.1 {
            let src_y = y as i32 - dy;
            if !(0..size.1 as i32).contains(&src_y) { continue; }
            let row = (y / TILE_H * cols) as usize;
            clean[row..row + cols as usize].fill(true);
            let dst = y as usize * stride;
            let src = src_y as usize * stride;
            expected[dst..dst + width].copy_from_slice(&source[src..src + width]);
        }
        for threads in [1, 4, 12] {
            let mut actual = source.clone();
            let mut target = Target::with_stride(&mut actual, size.0, size.1, stride);
            move_tiles(&raster::Spawn(threads), &mut target, size, cols, &clean, 0, dy);
            assert!(expected == actual, "dy={dy} threads={threads}");
        }
    }
}
