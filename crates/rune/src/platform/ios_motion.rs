//! iOS accelerometer readings for `Cx::device_motion`, pulled from `CMMotionManager` each frame
//! `LayerHost::frame` draws. Pulling needs no handler block or queue, and a reading the views
//! don't want is never taken.

#![allow(unsafe_code)]

use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};

#[link(name = "CoreMotion", kind = "framework")]
unsafe extern "C" {}

/// `CMAcceleration`: gravity plus user acceleration in g, on the device's axes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Acceleration {
    x: f64,
    y: f64,
    z: f64,
}

unsafe impl Encode for Acceleration {
    const ENCODING: Encoding = Encoding::Struct("?", &[Encoding::Double, Encoding::Double, Encoding::Double]);
}

struct Reader {
    manager: Retained<AnyObject>,
    rate: Option<f32>,
}

thread_local! {
    static READER: std::cell::RefCell<Option<Reader>> = const { std::cell::RefCell::new(None) };
}

/// Starts, retunes or stops the accelerometer to what the views ask, hands `rt` the latest
/// reading, and keeps frames coming at the asked rate.
pub(crate) fn poll(rt: &mut crate::runtime::RuntimeCore) {
    let want = rt.device_motion_rate();
    READER.with_borrow_mut(|slot| {
        if want.is_none() && slot.is_none() {
            return;
        }
        let reader = slot.get_or_insert_with(|| Reader { manager: unsafe { msg_send![class!(CMMotionManager), new] }, rate: None });
        let m = &*reader.manager;
        let available: bool = unsafe { msg_send![m, isAccelerometerAvailable] };
        if !available {
            return;
        }
        if want != reader.rate {
            match want {
                Some(hz) => unsafe {
                    let _: () = msg_send![m, setAccelerometerUpdateInterval: 1.0 / f64::from(hz)];
                    let _: () = msg_send![m, startAccelerometerUpdates];
                },
                None => unsafe { let _: () = msg_send![m, stopAccelerometerUpdates]; },
            }
            reader.rate = want;
        }
        if reader.rate.is_none() {
            return;
        }
        let data: Option<Retained<AnyObject>> = unsafe { msg_send![m, accelerometerData] };
        if let Some(data) = data {
            let a: Acceleration = unsafe { msg_send![&*data, acceleration] };
            let at: f64 = unsafe { msg_send![&*data, timestamp] };
            // CoreMotion reads -1 g on y upright; Android, and `DeviceMotion`, read +1.
            rt.push_device_motion([-a.x as f32, -a.y as f32, -a.z as f32], at);
        }
        rt.wake_for_device_motion();
    });
}
