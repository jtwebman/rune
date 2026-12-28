//! `ImagePage::dirty` as a presenter with textures of its own reads it: copying just those rows
//! after each frame has to keep the textures equal to the pages.

use crate::atlas::{Backing, IMAGE_ATLAS_SIZE, ImageAtlas};
use crate::pixels::Pixels;

/// Stands in for a presenter's texture of one page.
struct Texture {
    page_id: u64,
    height: u32,
    rgba: Vec<u8>,
}

#[derive(Default)]
struct Textures {
    pages: Vec<Option<Texture>>,
    /// Rows copied into textures that were there already, and pages those textures lost to a resize.
    rows: u32,
    resizes: u32,
}

impl Textures {
    /// Takes a frame: new textures in full, the others by their dirty rows.
    fn take(&mut self, atlas: &mut ImageAtlas, step: &str) {
        self.pages.resize_with(atlas.pages.len(), || None);
        for (index, page) in atlas.pages.iter().enumerate() {
            let slot = &mut self.pages[index];
            if !page.is_active() {
                *slot = None;
                continue;
            }
            let new = || Texture {
                page_id: page.page_id(),
                height: page.height,
                rgba: page.data().to_vec(),
            };
            let Some(texture) = slot.as_mut().filter(|t| t.page_id == page.page_id()) else {
                *slot = Some(new());
                continue;
            };
            if texture.height != page.height {
                assert_eq!(
                    page.dirty,
                    Some((0, page.height)),
                    "{step}: resized page {index}"
                );
                *texture = new();
                self.resizes += 1;
            } else if let Some((y0, y1)) = page.dirty {
                let row = page.width as usize * 4;
                let bytes = y0 as usize * row..y1.min(page.height) as usize * row;
                texture.rgba[bytes.clone()].copy_from_slice(&page.data()[bytes]);
                self.rows += y1 - y0;
            }
            assert!(
                texture.rgba == page.data(),
                "{step}: page {index} differs from its texture"
            );
        }
        atlas.clear_dirty_rows();
        assert!(atlas.pages.iter().all(|p| p.dirty.is_none()));
    }
}

fn picture(w: u32, h: u32, seed: u32) -> Pixels {
    let texel = |i: u32| {
        [
            i.wrapping_mul(seed | 1) as u8,
            (i >> 3) as u8,
            seed as u8,
            255,
        ]
    };
    Pixels::from_rgba(w, h, (0..w * h).flat_map(texel).collect())
}

#[test]
fn dirty_rows_keep_a_presenters_textures_equal_to_the_pages() {
    let mut atlas = ImageAtlas::default();
    let mut textures = Textures::default();
    let mut shown: Vec<(Pixels, u32, u32)> = Vec::new();
    let mut state = 7u32;
    let mut random = |below: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % below
    };
    for step in 0..500u32 {
        match random(12) {
            // Drop most of them, so the atlas has gaps to close.
            0 => shown.retain(|_| random(4) == 0),
            1 | 2 if !shown.is_empty() => {
                _ = shown.swap_remove(random(shown.len() as u32) as usize)
            }
            3 | 4 if !shown.is_empty() => {
                let (pixels, w, h) = &shown[random(shown.len() as u32) as usize];
                let bytes = vec![step as u8; (w * h * 4) as usize];
                pixels.update_rects(*w, *h, &bytes, &[[w / 4, h / 4, w / 2, h / 2]]);
            }
            _ => {
                let (w, h) = (16 + random(300), 16 + random(300));
                shown.push((picture(w, h, step), w, h));
            }
        }
        for (pixels, w, h) in &shown {
            assert!(atlas.place(pixels, [*w as f32, *h as f32]).is_some());
        }
        textures.take(&mut atlas, &format!("step {step}"));
        atlas.end_frame();
        match step % 29 {
            0 => atlas.rest(),
            14 => atlas.trim_unused(),
            _ => {}
        }
    }
    assert!(textures.rows > 0, "some pages were updated by row");
    assert!(textures.resizes > 0, "some pages were resized");
}

#[test]
fn a_page_started_over_is_dirty_in_full() {
    let mut atlas = ImageAtlas::default();
    let first = picture(64, 200, 1);
    let page = atlas.place(&first, [64.0, 200.0]).expect("place").page;
    let id = atlas.pages[page].page_id();
    atlas.clear_dirty_rows();
    atlas.pages[page].reset_shelves();
    assert_eq!(atlas.pages[page].page_id(), id);
    assert_eq!(atlas.pages[page].dirty, Some((0, atlas.pages[page].height)));
}

#[test]
fn clearing_dirty_rows_leaves_a_later_gpu_renderer_everything_to_upload() {
    let mut atlas = ImageAtlas::default();
    let image = picture(48, 32, 3);
    let placed = atlas.place(&image, [48.0, 32.0]).expect("place");
    atlas.clear_dirty_rows();
    atlas.set_backing(Backing::Gpu);
    let mut uploads = Vec::new();
    atlas.drain_page_uploads(placed.page, false, |x, y, w, h, _| {
        uploads.push([x, y, w, h])
    });
    assert_eq!(uploads, [placed.rect]);
}

#[test]
fn a_window_that_falls_back_from_the_gpu_reports_whole_pages() {
    let mut atlas = ImageAtlas::default();
    atlas.set_backing(Backing::Gpu);
    let image = picture(48, 32, 5);
    let placed = atlas.place(&image, [48.0, 32.0]).expect("place");
    atlas.drain_page_uploads(placed.page, false, |_, _, _, _, _| {});
    atlas.invalidate();
    atlas.set_backing(Backing::Cpu);
    let page = &atlas.pages[placed.page];
    assert_eq!(
        page.data().len(),
        (IMAGE_ATLAS_SIZE * page.height * 4) as usize
    );
    assert_eq!(page.dirty, Some((0, page.height)));
}
