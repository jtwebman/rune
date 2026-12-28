//! Lends the video layer (`RuneVideoLayer.kt`) and audio focus to an app's own video player.
//!
//! The layer is a window behind Rune's. An app opts in with `dev.rune.video_layer` in its manifest.

#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rune_core::android_ffi::{
    ANativeWindow_fromSurface, ANativeWindow_release, JNI_FALSE, JNI_TRUE, JNIEnv, jclass, jfloat,
    jint, jlong, jmethodID, jobject, jvalue,
};

use super::bridge::{
    self, LocalRef, jni_clear_exception, jni_delete_global_ref, jni_guard, jni_method, method_id,
    with_jni_env,
};

/// What a player hears about its [`VideoLayer`]. Called on the main thread.
pub trait VideoLayerClient: Send + Sync {
    /// The `ANativeWindow` to show frames in, or `None` when it goes away. It stays valid until
    /// the call with `None` returns, so by then nothing may use it.
    fn window(&self, window: Option<NonNull<c_void>>);

    fn focus(&self, change: FocusChange);

    /// The screen refreshed at `at`, in monotonic nanoseconds, and does so `rate` times a second.
    /// Called about twice a second while playing.
    fn refresh(&self, at: i64, rate: f32);
}

/// What another app's sound means for this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusChange {
    Gained,
    /// Play quietly until [`FocusChange::Gained`].
    Duck,
    /// Pause.
    Lost,
}

/// The video layer, until it is dropped or another player claims it.
pub struct VideoLayer {
    id: u64,
    object: jobject,
}

// SAFETY: `object` is a JNI global reference, which is valid on every thread, and the Java
// methods called on it may be called on any thread.
unsafe impl Send for VideoLayer {}
// SAFETY: as above.
unsafe impl Sync for VideoLayer {}

struct Client {
    client: Arc<dyn VideoLayerClient>,
    window: Option<NonNull<c_void>>,
}

// SAFETY: `window` is a reference counted `ANativeWindow`, which any thread may hold.
unsafe impl Send for Client {}

struct Class {
    class: jclass,
    open: jmethodID,
    resize: jmethodID,
    set_playing: jmethodID,
    request_focus: jmethodID,
    abandon_focus: jmethodID,
    close: jmethodID,
}

// SAFETY: a global class reference and method ids stay valid on all threads for the process.
unsafe impl Send for Class {}
// SAFETY: as above, and nothing changes them.
unsafe impl Sync for Class {}

static CLASS: OnceLock<Class> = OnceLock::new();
static CLIENTS: Mutex<Option<HashMap<u64, Client>>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn clients<R>(f: impl FnOnce(&mut HashMap<u64, Client>) -> R) -> R {
    let mut clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    f(clients.get_or_insert_default())
}

impl VideoLayer {
    /// Takes the layer from whoever has it. `None` when the app has no layer.
    pub fn claim(client: Arc<dyn VideoLayerClient>) -> Option<Self> {
        let class = CLASS.get()?;
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        clients(|all| all.insert(id, Client { client, window: None }));
        let object = with_jni_env(|env| {
            // SAFETY: `env` is attached to this thread, and `class` holds a live class and the
            // id of its static method `open(J)`.
            unsafe {
                let call = (**env).CallStaticObjectMethodA?;
                let new_global = (**env).NewGlobalRef?;
                let args = [jvalue { j: id as jlong }];
                let object = call(env, class.class, class.open, args.as_ptr());
                let failed = jni_clear_exception(env);
                let object = LocalRef::adopt(env, object);
                if failed || object.obj().is_null() {
                    return None;
                }
                Some(new_global(env, object.obj())).filter(|object| !object.is_null())
            }
        });
        match object.flatten() {
            Some(object) => Some(Self { id, object }),
            None => {
                clients(|all| all.remove(&id));
                None
            }
        }
    }

    /// The video's size in square pixels. The layer takes its shape.
    pub fn resize(&self, width: u32, height: u32) {
        let args = [jvalue { i: width as jint }, jvalue { i: height as jint }];
        self.call(|class| class.resize, &args);
    }

    /// While something plays, the screen stays on and [`VideoLayerClient::refresh`] is called.
    pub fn set_playing(&self, playing: bool) {
        let playing = if playing { JNI_TRUE } else { JNI_FALSE };
        self.call(|class| class.set_playing, &[jvalue { z: playing }]);
    }

    /// Asks other apps to stop their sound. False if this app may not play now.
    pub fn request_focus(&self) -> bool {
        let Some(class) = CLASS.get() else { return false };
        with_jni_env(|env| {
            // SAFETY: `self.object` is a live global reference, and `requestFocus` takes nothing
            // and returns a boolean.
            unsafe {
                let Some(call) = (**env).CallBooleanMethodA else { return false };
                let granted = call(env, self.object, class.request_focus, ptr::null());
                !jni_clear_exception(env) && granted != JNI_FALSE
            }
        })
        .unwrap_or(false)
    }

    pub fn abandon_focus(&self) {
        self.call(|class| class.abandon_focus, &[]);
    }

    fn call(&self, method: impl FnOnce(&Class) -> jmethodID, args: &[jvalue]) {
        let Some(class) = CLASS.get() else { return };
        with_jni_env(|env| {
            // SAFETY: `self.object` is a live global reference, and every caller passes the
            // arguments of its `void` method.
            unsafe {
                let Some(call) = (**env).CallVoidMethodA else { return };
                call(env, self.object, method(class), args.as_ptr());
                jni_clear_exception(env);
            }
        });
    }
}

impl Drop for VideoLayer {
    /// The window must no longer be in use.
    fn drop(&mut self) {
        self.call(|class| class.close, &[]);
        // SAFETY: `self.object` is this value's own global reference.
        with_jni_env(|env| unsafe { jni_delete_global_ref(env, self.object) });
        let client = clients(|all| all.remove(&self.id));
        release(client.and_then(|client| client.window));
    }
}

fn release(window: Option<NonNull<c_void>>) {
    if let Some(window) = window {
        // SAFETY: `window` came from `ANativeWindow_fromSurface`, and is released once.
        unsafe { ANativeWindow_release(window.as_ptr().cast()) };
    }
}

unsafe extern "system" fn native_surface(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    surface: jobject,
) {
    jni_guard((), || {
        let id = handle as u64;
        let window = if surface.is_null() {
            None
        } else {
            // SAFETY: `surface` is the live `Surface` Java passed.
            NonNull::new(unsafe { ANativeWindow_fromSurface(env, surface) }.cast::<c_void>())
        };
        let Some(client) = clients(|all| Some(all.get(&id)?.client.clone())) else {
            return release(window);
        };
        // The client lets go of the old window in here, so it is released after.
        client.window(window);
        let old = clients(|all| match all.get_mut(&id) {
            Some(client) => std::mem::replace(&mut client.window, window),
            None => window, // Dropped meanwhile.
        });
        release(old);
    });
}

unsafe extern "system" fn native_refresh(
    _env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    at: jlong,
    rate: jfloat,
) {
    jni_guard((), || {
        if let Some(client) = clients(|all| Some(all.get(&(handle as u64))?.client.clone())) {
            client.refresh(at, rate);
        }
    });
}

unsafe extern "system" fn native_focus(
    _env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    change: jint,
) {
    jni_guard((), || {
        // AudioManager's AUDIOFOCUS_GAIN, _LOSS, _LOSS_TRANSIENT and _LOSS_TRANSIENT_CAN_DUCK.
        let change = match change {
            1 => FocusChange::Gained,
            -1 | -2 => FocusChange::Lost,
            -3 => FocusChange::Duck,
            _ => return,
        };
        if let Some(client) = clients(|all| Some(all.get(&(handle as u64))?.client.clone())) {
            client.focus(change);
        }
    });
}

/// Finds the Java half. Without it (in a host that left it out) there is no layer.
///
/// # Safety
/// `env` must be valid on the thread running `JNI_OnLoad`, which can find the app's classes.
pub(super) unsafe fn register(env: *mut JNIEnv) {
    const NAME: &CStr = c"dev/rune/RuneNativeVideoLayer";
    let methods = [
        jni_method(
            c"nativeSurface",
            c"(JLandroid/view/Surface;)V",
            native_surface as *const () as *mut c_void,
        ),
        jni_method(
            c"nativeRefresh",
            c"(JJF)V",
            native_refresh as *const () as *mut c_void,
        ),
        jni_method(
            c"nativeFocus",
            c"(JI)V",
            native_focus as *const () as *mut c_void,
        ),
    ];
    // SAFETY: `env` is valid, and the signatures match `RuneNativeVideoLayer.kt`.
    unsafe {
        if !bridge::register_natives(env, NAME, &methods) {
            return;
        }
        let (Some(find_class), Some(static_method), Some(new_global)) = (
            (**env).FindClass,
            (**env).GetStaticMethodID,
            (**env).NewGlobalRef,
        ) else {
            return;
        };
        let class = LocalRef::adopt(env, find_class(env, NAME.as_ptr()));
        if jni_clear_exception(env) || class.obj().is_null() {
            return;
        }
        let open = static_method(
            env,
            class.obj(),
            c"open".as_ptr(),
            c"(J)Ldev/rune/RuneNativeVideoLayer;".as_ptr(),
        );
        jni_clear_exception(env);
        let method = |name, signature| method_id(env, class.obj(), name, signature);
        let mut found = Class {
            class: ptr::null_mut(),
            open,
            resize: method(c"resize", c"(II)V"),
            set_playing: method(c"setPlaying", c"(Z)V"),
            request_focus: method(c"requestFocus", c"()Z"),
            abandon_focus: method(c"abandonFocus", c"()V"),
            close: method(c"close", c"()V"),
        };
        let all = [
            found.open,
            found.resize,
            found.set_playing,
            found.request_focus,
            found.abandon_focus,
            found.close,
        ];
        if all.iter().any(|method| method.is_null()) {
            return;
        }
        found.class = new_global(env, class.obj());
        if !found.class.is_null() {
            let _ = CLASS.set(found);
        }
    }
}
