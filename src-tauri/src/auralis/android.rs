//! Android's side of `remote.rs`: `AuralisPlayer.kt` asks here what is done outside the page, and shows there what it
//! is told.

use std::sync::OnceLock;

use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::sys::jboolean;
use jni::{JNIEnv, JavaVM};

/// The app's `AuralisPlayer`, and what it runs on.
static PLAYER: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_register(env: JNIEnv, player: JObject) {
    let found = env.get_java_vm().and_then(|vm| Ok((vm, env.new_global_ref(player)?)));
    match found {
        Ok(found) => drop(PLAYER.set(found)),
        Err(e) => tracing::error!("[AURALIS] nothing can be shown outside the page: {e}"),
    }
}

/// Whether Auralis's queue does what is named.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_takes(
    mut env: JNIEnv,
    _player: JObject,
    name: JString,
) -> jboolean {
    let name: Option<String> = env.get_string(&name).ok().map(Into::into);
    name.is_some_and(|name| super::action(&name)).into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_writes(_env: JNIEnv, _player: JObject) -> jboolean {
    super::writes().into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_online(_env: JNIEnv, _player: JObject) {
    super::online();
}

/// Whether the network used from now on may cost by what goes over it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_network(
    _env: JNIEnv,
    _player: JObject,
    metered: jboolean,
) {
    super::offline::is_metered(metered != 0);
}

/// Has downloads go on, `opened` when the person opened the app. False when they can't.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_resume(
    _env: JNIEnv,
    _player: JObject,
    opened: jboolean,
) -> jboolean {
    super::offline::resume(opened != 0).into()
}

/// Has the app look for what is new, of which the person hears if `tells`. False when it can't.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_audionplayer_audion_AuralisPlayer_news(
    _env: JNIEnv,
    _player: JObject,
    tells: jboolean,
) -> jboolean {
    super::news::check(tells != 0).into()
}

pub(super) fn tell(what: &str) {
    let Some((vm, player)) = PLAYER.get() else { return };
    let told = vm.attach_current_thread().and_then(|mut env| {
        let what = env.new_string(what)?;
        let told = env.call_method(player, "hear", "(Ljava/lang/String;)V", &[JValue::Object(&what)]);
        // One that is left makes the next call here end the app.
        if env.exception_check()? {
            env.exception_describe()?;
            env.exception_clear()?;
        }
        told
    });
    if let Err(e) = told {
        tracing::error!("[AURALIS] nothing was shown outside the page: {e}");
    }
}
