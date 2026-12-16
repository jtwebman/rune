//! Exercise the library as a downstream app so cfg(test) cannot mask the lean build.
use rune::{Cx, El, Env, RetainedRegion, Runtime, col, el};
use std::cell::Cell;

#[derive(Default)]
struct State {
    region: RetainedRegion,
    views: Cell<usize>,
    active: bool,
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    s.views.set(s.views.get() + 1);
    let status = s.region.view("status", |s: &State, _: &mut Cx<State>| {
        el().key(if s.active { "active" } else { "idle" })
            .size(48.0, 24.0)
    });
    col()
        .size(48.0, 48.0)
        .child(status.size(48.0, 24.0))
        .child(el().key("sibling").size(48.0, 24.0))
}

#[test]
fn retained_updates_reach_the_tree_with_or_without_isolated_splicing() {
    let mut rt = Runtime::new(State::default(), view, (48.0, 48.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert_eq!(rt.state.views.get(), 1);
    for (i, active) in [true, false].into_iter().enumerate() {
        assert!(rt.update_retained(|s, tx| {
            s.active = active;
            tx.instant();
            s.region.invalidate();
        }));
        rt.frame(1.0 / 60.0);
        let nodes = rt.elements();
        let has = |key: &str| {
            nodes
                .iter()
                .any(|node| !node.exiting && node.key.as_deref() == Some(key))
        };
        assert_eq!(has("active"), active);
        assert_eq!(has("idle"), !active);
        assert!(has("sibling"));
        assert!(rt.state.region.is_mounted());
        if cfg!(feature = "retained-splice") {
            assert_eq!(rt.state.views.get(), 1);
            assert_eq!(rt.retained_stats().splices as usize, i + 1);
        } else {
            assert_eq!(rt.state.views.get(), i + 2);
            assert_eq!(rt.retained_stats().splices, 0);
        }
    }
}
