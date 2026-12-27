use super::menu_press::{MenuPress, PressKind};

fn unasked() -> bool {
    panic!("the app is asked only when the press starts")
}

#[test]
fn a_press_the_app_used_never_reaches_the_system() {
    for end in [PressKind::Ended, PressKind::Cancelled] {
        let mut menu = MenuPress::default();
        assert!(!menu.step(PressKind::Began, || true));
        assert!(!menu.step(PressKind::Changed, unasked));
        assert!(!menu.step(end, unasked));
        assert_eq!(menu, MenuPress::System);
    }
}

#[test]
fn a_press_nothing_used_reaches_the_system_whole() {
    let mut menu = MenuPress::default();
    assert!(menu.step(PressKind::Began, || false));
    assert!(menu.step(PressKind::Changed, unasked));
    assert!(menu.step(PressKind::Ended, unasked));
}

#[test]
fn each_press_asks_the_app_again() {
    let mut menu = MenuPress::default();
    assert!(!menu.step(PressKind::Began, || true));
    assert!(!menu.step(PressKind::Ended, unasked));
    assert!(menu.step(PressKind::Began, || false));
    assert!(menu.step(PressKind::Ended, unasked));
}

#[test]
fn a_press_that_started_elsewhere_ends_at_the_system() {
    assert!(MenuPress::default().step(PressKind::Ended, unasked));
}
