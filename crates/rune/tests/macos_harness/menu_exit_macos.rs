//! An app whose own items are in the menu bar ends cleanly when it calls `std::process::exit`
//! from a handler. `exit` destroys the main thread's locals in no set order, and the menu bar's
//! items used to be taken out from there, reading a local already gone, so the process aborted.
//! Opens a window, so it only runs with RUNE_GUI_TESTS=1 in a logged-in GUI session.

pub fn main() { mac::main() }

#[cfg(target_os = "macos")]
mod mac {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;
    use std::time::Duration;

    use rune::{App, AppSpec, MenuItem, Tx, el};

    const CASE: &str = "RUNE_MENU_EXIT_CASE";

    pub fn main() {
        if std::env::var_os(CASE).is_some() { child() } else { parent() }
    }

    fn parent() {
        let out = Command::new(std::env::current_exe().expect("current_exe"))
            .env_remove("RUNE_HARNESS_SUITE")
            .env(CASE, "1")
            .env("RUST_BACKTRACE", "0")
            .output()
            .expect("spawn child");
        let log = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(log.contains("MENUS_IN"), "the child never put its items in the menu bar:\n{log}");
        assert_eq!(out.status.signal(), None, "the child aborted on exit: {:?}\n{log}", out.status);
        assert_eq!(out.status.code(), Some(0), "{log}");
        println!("menu_exit_macos: ok");
    }

    fn nothing(_: &mut (), _: &mut Tx) {}

    fn child() {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(15));
            eprintln!("menu_exit_macos: child timed out");
            std::process::exit(99);
        });
        let key = |s: &str| s.parse().unwrap();
        let app = App::new(AppSpec::new("menu exit", (160.0, 100.0), || (), |_, _| el()))
            .args(Vec::<String>::new())
            .keep_running()
            .standard_menus()
            .menu_item(MenuItem::new("Undo", nothing).id("undo").menu("Edit").key_equivalent(key("cmd+z")))
            .menu_item(MenuItem::new("Back", nothing).id("back").menu("Go").key_equivalent(key("cmd+bracketleft")));
        let handle = app.handle();
        let later = handle.clone();
        // The bar takes the items once the first frame is on its way; exit well after that.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            later.update(|_, _| {
                assert!(go_menu_is_in_the_bar(), "the Go menu never reached the menu bar");
                eprintln!("MENUS_IN");
                std::process::exit(0);
            });
        });
        app.run();
    }

    fn go_menu_is_in_the_bar() -> bool {
        let mtm = objc2::MainThreadMarker::new().expect("main thread");
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        let Some(root) = app.mainMenu() else { return false };
        (0..root.numberOfItems()).filter_map(|i| root.itemAtIndex(i)).any(|i| i.title().to_string() == "Go")
    }
}
