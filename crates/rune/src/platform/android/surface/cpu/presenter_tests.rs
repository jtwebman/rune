#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use super::PresenterSlot;
use crate::pixels::ImageAtlas;
use crate::render::cpu_boot::{FramePresenter, PresentFrame, Scene};
use crate::text::Atlas;

#[derive(Default)]
struct Log {
    calls: RefCell<Vec<String>>,
    fail_attach: Cell<bool>,
    present: RefCell<Option<Result<bool, String>>>,
}

impl Log {
    fn add(&self, call: impl Into<String>) {
        self.calls.borrow_mut().push(call.into());
    }

    fn take(&self) -> Vec<String> {
        self.calls.take()
    }
}

struct Fake(Rc<Log>);

impl FramePresenter for Fake {
    unsafe fn attach(
        &mut self,
        window: *mut c_void,
        size: (u32, u32),
        transparent: bool,
    ) -> Result<(), String> {
        self.0
            .add(format!("attach {} {size:?} {transparent}", window.addr()));
        if self.0.fail_attach.get() {
            Err("no context".to_owned())
        } else {
            Ok(())
        }
    }

    fn resize(&mut self, size: (u32, u32)) {
        self.0.add(format!("resize {size:?}"));
    }

    fn detach(&mut self) {
        self.0.add("detach");
    }

    fn present(&mut self, frame: &PresentFrame<'_>) -> Result<bool, String> {
        self.0.add(format!("present {:?}", frame.size));
        self.0.present.borrow().clone().unwrap_or(Ok(true))
    }

    fn trim(&mut self) {
        self.0.add("trim");
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.0.add("drop");
    }
}

fn slot() -> (PresenterSlot, Rc<Log>) {
    let log = Rc::new(Log::default());
    (
        PresenterSlot::new(Some(Box::new(Fake(Rc::clone(&log))))),
        log,
    )
}

fn attach(slot: &mut PresenterSlot, window: usize, size: (u32, u32), transparent: bool) {
    // SAFETY: `Fake` never dereferences the window.
    unsafe { slot.attach(std::ptr::without_provenance_mut(window), size, transparent) };
}

fn present(slot: &mut PresenterSlot, size: (u32, u32)) -> Option<bool> {
    let (atlas, images, clear) = (Atlas::new(), ImageAtlas::default(), [0.0, 0.0, 0.0, 1.0]);
    slot.present(&PresentFrame {
        scene: &Scene::new(&[], &atlas, &images, size, clear),
        instances: &[],
        spatial_nodes: &[],
        atlas: &atlas,
        images: &images,
        size,
        clear,
        fade_stops: [0.0; 2],
        srgb_blend: true,
    })
}

#[test]
fn without_a_presenter_the_cpu_has_the_window() {
    let mut slot = PresenterSlot::new(None);
    attach(&mut slot, 1, (8, 8), false);
    assert!(!slot.is_on() && !slot.is_attached());
    assert_eq!(present(&mut slot, (8, 8)), None);
    slot.trim();
    slot.resize((9, 9));
    slot.detach();
    assert!(!slot.is_on());
}

#[test]
fn it_attaches_once_and_again_when_transparency_or_the_window_changes() {
    let (mut slot, log) = slot();
    assert!(slot.is_on() && !slot.is_attached());
    assert_eq!(present(&mut slot, (8, 8)), None, "no window yet");
    slot.resize((9, 9));
    assert!(log.take().is_empty(), "nothing to resize or draw into");

    attach(&mut slot, 1, (8, 8), false);
    attach(&mut slot, 1, (8, 8), false);
    assert_eq!(present(&mut slot, (8, 8)), Some(true));
    assert_eq!(log.take(), ["attach 1 (8, 8) false", "present (8, 8)"]);

    slot.resize((8, 8));
    slot.resize((16, 8));
    slot.resize((16, 8));
    assert_eq!(log.take(), ["resize (16, 8)"]);

    attach(&mut slot, 1, (16, 8), true);
    assert_eq!(log.take(), ["detach", "attach 1 (16, 8) true"]);

    slot.detach();
    slot.detach();
    slot.trim();
    assert!(slot.is_on() && !slot.is_attached());
    attach(&mut slot, 2, (4, 4), true);
    assert_eq!(log.take(), ["detach", "trim", "attach 2 (4, 4) true"]);

    *log.present.borrow_mut() = Some(Ok(false));
    assert_eq!(present(&mut slot, (4, 4)), Some(false));
    assert!(slot.is_attached());
}

#[test]
fn a_failed_attach_leaves_the_window_to_the_cpu_for_good() {
    let (mut slot, log) = slot();
    log.fail_attach.set(true);
    attach(&mut slot, 1, (8, 8), false);
    assert_eq!(log.take(), ["attach 1 (8, 8) false", "drop"]);
    log.fail_attach.set(false);
    attach(&mut slot, 1, (8, 8), false);
    assert!(!slot.is_on());
    assert!(log.take().is_empty());
}

#[test]
fn a_failed_frame_lets_go_of_the_window_before_the_cpu_paints_it() {
    let (mut slot, log) = slot();
    attach(&mut slot, 1, (8, 8), false);
    _ = log.take();
    *log.present.borrow_mut() = Some(Err("context lost".to_owned()));
    assert_eq!(present(&mut slot, (8, 8)), None);
    assert_eq!(log.take(), ["present (8, 8)", "detach", "drop"]);
    attach(&mut slot, 1, (8, 8), false);
    assert!(!slot.is_on());
    assert!(log.take().is_empty());
}
