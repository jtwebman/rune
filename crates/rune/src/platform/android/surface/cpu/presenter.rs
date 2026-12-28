//! Which of the app's [`FramePresenter`] and `CpuPainter` has the window.
//!
//! Only one of them may connect to an `ANativeWindow`, so a presenter gets it first, and the CPU
//! only once the presenter has failed and let go. From then on the CPU keeps it.

#![allow(unsafe_code)]

use std::ffi::c_void;

use crate::render::cpu_boot::{FramePresenter, PresentFrame};

enum State {
    /// None is installed, or it failed: the CPU paints.
    Off,
    /// Holds no window.
    Idle(Box<dyn FramePresenter>),
    /// Holds the window.
    Attached {
        presenter: Box<dyn FramePresenter>,
        size: (u32, u32),
        transparent: bool,
    },
}

pub(super) struct PresenterSlot(State);

impl PresenterSlot {
    pub(super) fn new(presenter: Option<Box<dyn FramePresenter>>) -> Self {
        Self(presenter.map_or(State::Off, State::Idle))
    }

    /// Whether the window is the presenter's to connect to, now or at the next draw.
    pub(super) fn is_on(&self) -> bool {
        !matches!(self.0, State::Off)
    }

    pub(super) fn is_attached(&self) -> bool {
        matches!(self.0, State::Attached { .. })
    }

    /// Gives the presenter `window`, unless it has it already with the same transparency.
    ///
    /// # Safety
    /// `window` must be live, with nothing else connected to it, until [`Self::detach`] returns
    /// or [`Self::is_on`] is false.
    pub(super) unsafe fn attach(
        &mut self,
        window: *mut c_void,
        size: (u32, u32),
        transparent: bool,
    ) {
        if matches!(self.0, State::Attached { transparent: now, .. } if now != transparent) {
            self.detach();
        }
        self.0 = match std::mem::replace(&mut self.0, State::Off) {
            State::Idle(mut presenter) => {
                // SAFETY: the caller guarantees what `attach` asks of `window`.
                match unsafe { presenter.attach(window, size, transparent) } {
                    Ok(()) => State::Attached {
                        presenter,
                        size,
                        transparent,
                    },
                    Err(why) => {
                        eprintln!(
                            "rune: frame presenter could not attach ({why}); using the CPU renderer"
                        );
                        State::Off
                    }
                }
            }
            state => state,
        };
    }

    pub(super) fn resize(&mut self, to: (u32, u32)) {
        if let State::Attached {
            presenter, size, ..
        } = &mut self.0
            && *size != to
        {
            *size = to;
            presenter.resize(to);
        }
    }

    pub(super) fn detach(&mut self) {
        self.0 = match std::mem::replace(&mut self.0, State::Off) {
            State::Attached { mut presenter, .. } => {
                presenter.detach();
                State::Idle(presenter)
            }
            state => state,
        };
    }

    pub(super) fn trim(&mut self) {
        match &mut self.0 {
            State::Off => {}
            State::Idle(presenter) | State::Attached { presenter, .. } => presenter.trim(),
        }
    }

    /// Shows `frame`, and says whether it differed from the one on screen. `None` when the CPU
    /// has to paint it: no presenter has the window, or it failed just now and let go.
    pub(super) fn present(&mut self, frame: &PresentFrame<'_>) -> Option<bool> {
        let State::Attached { presenter, .. } = &mut self.0 else {
            return None;
        };
        match presenter.present(frame) {
            Ok(changed) => Some(changed),
            Err(why) => {
                eprintln!("rune: frame presenter failed ({why}); using the CPU renderer");
                self.detach();
                self.0 = State::Off;
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "presenter_tests.rs"]
mod tests;
