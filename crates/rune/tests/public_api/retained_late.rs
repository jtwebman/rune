use rune::{Cx, El, Env, RetainedRegion, Runtime, col, el};
use std::cell::Cell;

#[derive(Default)]
struct State {
    region: Option<RetainedRegion>,
    views: Cell<usize>,
    active: bool,
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    s.views.set(s.views.get() + 1);
    let mut root = col()
        .size(48.0, 48.0)
        .child(el().key("sibling").size(48.0, 24.0));
    if let Some(region) = &s.region {
        let status = region.view("status", |s: &State, _: &mut Cx<State>| {
            el().key(if s.active { "active" } else { "idle" })
                .size(48.0, 24.0)
        });
        root = root.child(status.size(48.0, 24.0));
    }
    root
}

#[test]
fn first_region_after_initial_frame_splices_and_unmounts() {
    let mut rt = Runtime::new(State::default(), view, (48.0, 48.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.retained_stats().mounted, 0);
    assert_eq!(rt.state.views.get(), 1);

    rt.update(|s, _| s.region = Some(RetainedRegion::default()));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.retained_stats().mounted, 1);
    assert_eq!(rt.state.views.get(), 2);

    for (i, active) in [true, false].into_iter().enumerate() {
        assert!(rt.update_retained(|s, tx| {
            s.active = active;
            tx.instant();
            assert!(s.region.as_ref().unwrap().invalidate());
        }));
        rt.frame(1.0 / 60.0);
        let nodes = rt.elements();
        let has = |key: &str| {
            nodes
                .iter()
                .any(|n| !n.exiting && n.key.as_deref() == Some(key))
        };
        assert_eq!(has("active"), active);
        assert_eq!(has("idle"), !active);
        assert!(has("sibling"));
        assert_eq!(rt.state.views.get(), 2);
        assert_eq!(rt.retained_stats().splices as usize, i + 1);
    }

    rt.update(|s, _| s.region = None);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.retained_stats().mounted, 0);
    assert_eq!(rt.state.views.get(), 3);
}
