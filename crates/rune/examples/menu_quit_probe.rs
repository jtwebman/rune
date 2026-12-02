//! Quits an app that has standard menus and its own items with key equivalents, the way a
//! document app sets up Edit and Go menus. It must exit with status 0.
//!
//! `cargo run -p rune --example menu_quit_probe` quits through `AppHandle::quit` once the window
//! is up, `-- --terminate` through `-[NSApplication terminate:]` as ⌘Q does, `-- --exit` with
//! `std::process::exit` from a handler, and `-- --stay` leaves it open to quit by hand.
use rune::{App, AppHandle, AppSpec, CloseResponse, MenuItem, QuitResponse, Tx, text};
use std::io::Write;

#[derive(Default)]
struct State { undo: u32, redo: u32, back: u32, forward: u32 }

fn undo(s: &mut State, _: &mut Tx) { s.undo += 1; }
fn redo(s: &mut State, _: &mut Tx) { s.redo += 1; }
fn back(s: &mut State, _: &mut Tx) { s.back += 1; }
fn forward(s: &mut State, _: &mut Tx) { s.forward += 1; }

fn items(can_undo: bool) -> Vec<MenuItem<State>> {
    let key = |s: &str| s.parse().unwrap();
    vec![
        MenuItem::new("Undo", undo).id("undo").menu("Edit").key_equivalent(key("cmd+z")).enabled(can_undo),
        MenuItem::new("Redo", redo).id("redo").menu("Edit").key_equivalent(key("cmd+shift+z")).after("undo"),
        MenuItem::new("Back", back).id("back").menu("Go").key_equivalent(key("cmd+bracketleft")),
        MenuItem::new("Forward", forward).id("forward").menu("Go").key_equivalent(key("cmd+bracketright")),
    ]
}

/// What ⌘Q and the app menu's Quit send, `-[NSApplication terminate:]`, from the run loop
/// rather than from inside a Rune handler.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn terminate_as_quit_does() {
    let app = objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
    let nil: *const objc2::runtime::AnyObject = std::ptr::null();
    // SAFETY: main thread; `terminate:` takes one object argument, here nil.
    unsafe {
        let _: () = objc2::msg_send![&*app, performSelector: objc2::sel!(terminate:), withObject: nil, afterDelay: 0.0f64];
    }
}
#[cfg(not(target_os = "macos"))]
fn terminate_as_quit_does() {}

fn main() {
    let stay = std::env::args().any(|a| a == "--stay");
    let mut app = App::new(AppSpec::new("Rune menu quit probe", (360.0, 160.0), State::default, |s, _| {
        text(format!("undo {} redo {} back {} forward {}", s.undo, s.redo, s.back, s.forward))
    }))
    .init(State::default)
    .keep_running()
    .standard_menus()
    .on_quit_request(|_, _| QuitResponse::Quit)
    .on_close_request(|_, _| CloseResponse::Close);
    for item in items(true) { app = app.menu_item(item); }
    let handle: AppHandle<State> = app.handle();
    let menus = handle.clone();
    handle.update(move |_, _| {
        let errors = menus.take_menu_errors();
        assert!(errors.is_empty(), "{errors:?}");
        menus.set_menu(items(false)).unwrap();
        println!("READY");
        std::io::stdout().flush().unwrap();
    });
    let terminate = std::env::args().any(|a| a == "--terminate");
    let exit = std::env::args().any(|a| a == "--exit");
    if !stay {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if exit { handle.update(|_, _| std::process::exit(0)); }
            else if terminate { handle.update(|_, _| terminate_as_quit_does()); } else { handle.quit(); }
        });
    }
    app.run();
    println!("EXITED");
}
