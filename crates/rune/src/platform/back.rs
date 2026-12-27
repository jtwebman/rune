//! What a system Back press does, shared by the hosts that have one (Android and tvOS): the app
//! gets it first, and the host passes it on to the system when nothing used it.

/// Dispatches a predictive back gesture event directly to `rt`'s `El::on_back_gesture` /
/// `App::on_back_gesture` handlers and returns whether any handler consumed it.
pub(crate) fn dispatch_back_gesture_core(
    rt: &mut crate::runtime::RuntimeCore,
    app: &mut dyn crate::runtime::AppDriver,
    event: crate::BackGestureEvent,
) -> bool {
    rt.back_gesture(app, event)
}

/// Routes a system Back press (Android Back, the Menu button of an Apple TV remote) through `rt`
/// as `Key::Escape` on a synchronous zero-dt frame and returns whether Rune consumed the key
/// (`RuntimeCore::take_key_consumed`).
///
/// Mirrors the web host's key-consumption contract: active modals, app `on_key` panels, focused
/// text fields (blur or IME composition), and active drags consume Escape so the app stays;
/// focused controls that ignore Escape (such as a tapped button or switch) return `false` so
/// the system goes back or leaves the app.
pub(crate) fn dispatch_back_escape_core(
    rt: &mut crate::runtime::RuntimeCore,
    app: &mut dyn crate::runtime::AppDriver,
) -> bool {
    rt.take_key_consumed();
    rt.key(crate::KeyEvent {
        key: crate::Key::Escape,
        mods: crate::Mods::default(),
    });
    rt.frame(app, 0.0);
    rt.take_key_consumed()
}
