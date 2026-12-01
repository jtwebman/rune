//! Device tilt from the motion sensor: [`Cx::device_motion`](crate::Cx::device_motion) asks for
//! it, a host feeds raw readings through [`Runtime::push_device_motion`](crate::Runtime::push_device_motion).
//!
//! | Platform | Source | Who reads it |
//! | --- | --- | --- |
//! | iOS | `CMMotionManager` accelerometer, pulled each frame | `LayerHost::frame` |
//! | Android | `SensorManager` `TYPE_ACCELEROMETER` | `RuneView`, through `nativeMotion` |
//! | macOS, Windows, Linux, web, tvOS | none | the app maps the pointer with [`DeviceMotion::tilted`] |

use std::cell::Cell;

/// Gravity in g along the screen's axes: x toward its right edge, y toward its top edge, z out
/// of the screen, as Android reports its accelerometer. A phone upright in portrait reads
/// `[0, 1, 0]`, lying face up `[0, 0, 1]`; iOS readings are negated to match.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeviceMotion {
    pub gravity: [f32; 3],
}

impl DeviceMotion {
    /// What a device lying face up reads once tipped so gravity has `x` and `y` along the
    /// screen (each clamped to -1..1): the reading a desktop app makes from the pointer, so the
    /// code that turns a reading into tilt is the same on every platform.
    pub fn tilted(x: f32, y: f32) -> Self {
        let clean = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
        let (x, y) = (clean(x), clean(y));
        Self { gravity: [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()] }
    }
}

/// How often a view wants readings and how much to smooth them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionAsk {
    pub(crate) rate_hz: f32,
    pub(crate) smoothing: f32,
}

/// What the views asked for and the filtered reading, shared by the runtime and each view's
/// `Cx`.
#[derive(Debug, Default)]
pub(crate) struct DeviceMotionState {
    asked: Cell<Option<MotionAsk>>,
    filtered: Cell<Option<[f32; 3]>>,
    last_at: Cell<f64>,
}

impl DeviceMotionState {
    /// A view run starts with nothing asked.
    pub(crate) fn begin_view(&self) {
        self.asked.set(None);
    }

    /// The fastest rate and the lightest smoothing any view asked for this run.
    pub(crate) fn ask(&self, rate_hz: f32, smoothing: f32) -> Option<DeviceMotion> {
        let rate_hz = if rate_hz.is_finite() { rate_hz.clamp(1.0, 200.0) } else { 20.0 };
        let smoothing = if smoothing.is_finite() { smoothing.clamp(0.01, 1.0) } else { 1.0 };
        let ask = match self.asked.get() {
            Some(a) => MotionAsk { rate_hz: a.rate_hz.max(rate_hz), smoothing: a.smoothing.max(smoothing) },
            None => MotionAsk { rate_hz, smoothing },
        };
        self.asked.set(Some(ask));
        self.filtered.get().map(|gravity| DeviceMotion { gravity })
    }

    /// The rate a host should run its sensor at, or `None` to stop it.
    pub(crate) fn rate(&self) -> Option<f32> {
        self.asked.get().map(|a| a.rate_hz)
    }

    /// Takes a raw reading at `at` seconds. Readings closer together than the asked rate are
    /// dropped, the rest smoothed one pole: `filtered += (raw - filtered) * smoothing`. Returns
    /// whether the filtered reading changed.
    pub(crate) fn push(&self, raw: [f32; 3], at: f64) -> bool {
        let Some(ask) = self.asked.get() else { return false };
        if !raw.iter().all(|v| v.is_finite()) {
            return false;
        }
        let prev = self.filtered.get();
        if prev.is_some() && at - self.last_at.get() < 0.9 / f64::from(ask.rate_hz) {
            return false;
        }
        self.last_at.set(at);
        let next = match prev {
            None => raw,
            Some(f) => std::array::from_fn(|k| f[k] + (raw[k] - f[k]) * ask.smoothing),
        };
        self.filtered.set(Some(next));
        prev != Some(next)
    }
}
