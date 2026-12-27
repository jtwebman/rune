//! Which presses of the Apple TV remote's Menu (Back) button go on to UIKit.
//!
//! The app sees the press first, as `Key::Escape`. When nothing used it, UIKit has to get the whole
//! press, from `pressesBegan:` to `pressesEnded:`, to return to the Home Screen. When the app did
//! use it, UIKit must see none of it, or the app closes while it goes one screen back.

/// The part of a press that UIKit reports (`pressesBegan:` and so on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PressKind {
    Began,
    Changed,
    Ended,
    Cancelled,
}

/// Who owns the Menu press that is down.
#[cfg(any(target_os = "tvos", test))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MenuPress {
    /// No press is down, or its start was not seen here: UIKit gets what comes.
    #[default]
    System,
    /// The app used the press.
    App,
}

#[cfg(any(target_os = "tvos", test))]
impl MenuPress {
    /// Advances by one `kind`, asking the app through `used` when the press starts. Returns whether
    /// UIKit gets this part of the press.
    pub(crate) fn step(&mut self, kind: PressKind, used: impl FnOnce() -> bool) -> bool {
        if kind == PressKind::Began {
            *self = if used() { Self::App } else { Self::System };
        }
        let system = *self == Self::System;
        if matches!(kind, PressKind::Ended | PressKind::Cancelled) {
            *self = Self::System;
        }
        system
    }
}
