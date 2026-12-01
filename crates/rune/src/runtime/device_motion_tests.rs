use crate::{Cx, DeviceMotion, El, Env, Runtime, el};

#[derive(Default)]
struct State {
    asking: bool,
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let reading = if s.asking { cx.device_motion(20.0, 0.5) } else { None };
    SEEN.with(|seen| seen.set((reading, seen.get().1 + 1)));
    el()
}

thread_local! {
    static SEEN: std::cell::Cell<(Option<DeviceMotion>, u32)> = const { std::cell::Cell::new((None, 0)) };
}

#[test]
fn a_view_that_asks_gets_smoothed_readings_at_its_rate() {
    let mut rt = Runtime::new(State { asking: true, ..State::default() }, view, (100.0, 100.0), Env::new(true, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.device_motion_rate(), Some(20.0));
    assert_eq!(SEEN.get().0, None, "no reading yet");

    rt.push_device_motion([0.2, 0.8, 0.4], 1.0);
    rt.frame(0.0);
    let runs = SEEN.get().1;
    assert_eq!(SEEN.get().0.map(|m| m.gravity), Some([0.2, 0.8, 0.4]), "the first reading lands as is");

    // 10 ms later is faster than 20 a second: dropped, and the view does not run again.
    rt.push_device_motion([1.0, 0.0, 0.0], 1.01);
    rt.frame(0.0);
    assert_eq!(SEEN.get().1, runs);

    // 50 ms later: halfway to the new reading.
    rt.push_device_motion([1.0, 0.0, 0.0], 1.05);
    rt.frame(0.0);
    let g = SEEN.get().0.expect("a reading").gravity;
    assert!((g[0] - 0.6).abs() < 1e-6 && (g[1] - 0.4).abs() < 1e-6 && (g[2] - 0.2).abs() < 1e-6, "{g:?}");

    rt.update(|s, _| s.asking = false);
    rt.frame(0.0);
    assert_eq!(rt.device_motion_rate(), None, "the host stops the sensor once no view asks");
    rt.push_device_motion([0.0, 0.0, 1.0], 2.0);
    rt.update(|s, _| s.asking = true);
    rt.frame(0.0);
    assert_eq!(SEEN.get().0.map(|m| m.gravity[0]), Some(0.6), "readings nobody asked for are ignored");
}

#[test]
fn a_pointer_tilt_reads_like_a_tipped_device() {
    assert_eq!(DeviceMotion::tilted(0.0, 0.0).gravity, [0.0, 0.0, 1.0]);
    let g = DeviceMotion::tilted(0.6, -0.8).gravity;
    assert!((g[0] - 0.6).abs() < 1e-6 && (g[1] + 0.8).abs() < 1e-6 && g[2].abs() < 1e-3);
    assert_eq!(DeviceMotion::tilted(3.0, f32::NAN).gravity, [1.0, 0.0, 0.0]);
}
