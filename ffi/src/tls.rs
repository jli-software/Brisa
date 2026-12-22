//! Android checks certificates in Java (`rustls-platform-verifier`): the
//! library needs the app's context once, before the first request. Elsewhere
//! there is nothing to do.

/// Whether requests can check certificates. Without it the first request
/// would panic somewhere in a background thread.
#[cfg(not(target_os = "android"))]
pub fn ready() -> bool {
    true
}

#[cfg(target_os = "android")]
pub use android::ready;

#[cfg(target_os = "android")]
mod android {
    use std::sync::atomic::{AtomicBool, Ordering};

    use jni::EnvUnowned;
    use jni::errors::ThrowRuntimeExAndDefault;
    use jni::jni_mangle;
    use jni::objects::{JClass, JObject};

    static READY: AtomicBool = AtomicBool::new(false);

    pub fn ready() -> bool {
        READY.load(Ordering::Acquire)
    }

    /// `brisa.core.Tls.init(context)` in Kotlin. Calling it again is fine.
    #[jni_mangle("brisa.core.Tls", "init")]
    pub fn init<'caller>(
        mut env: EnvUnowned<'caller>,
        _class: JClass<'caller>,
        context: JObject<'caller>,
    ) {
        env.with_env(|env| -> jni::errors::Result<()> {
            rustls_platform_verifier::android::init_with_env(env, context)?;
            READY.store(true, Ordering::Release);
            Ok(())
        })
        .resolve::<ThrowRuntimeExAndDefault>();
    }
}
