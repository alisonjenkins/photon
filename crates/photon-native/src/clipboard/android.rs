//! The clipboard on Android, through `android.content.ClipboardManager` over JNI. Only Android's
//! own classes are used, so no dex is needed. Clipboard contents are never logged.

use jni::Env;

use photon_api::encryption::RecoveryKey;

use crate::phone::with_activity;

/// Android 13's hint that a clip is sensitive. The string, not the constant: the constant only
/// exists from API 33, and an older phone would fail to link it.
const IS_SENSITIVE: &str = "android.content.extra.IS_SENSITIVE";

jni::bind_java_type! {
    Context => "android.content.Context",
    type_map {
        ClipboardManager => "android.content.ClipboardManager"
    },
    fields {
        #[allow(non_snake_case)]
        static CLIPBOARD_SERVICE: JString
    },
    methods {
        fn get_system_service(name: JString) -> jni::objects::JObject
    }
}

jni::bind_java_type! {
    ClipboardManager => "android.content.ClipboardManager",
    type_map {
        ClipData => "android.content.ClipData"
    },
    methods {
        fn set_primary_clip(clip: ClipData)
    }
}

jni::bind_java_type! {
    ClipData => "android.content.ClipData",
    type_map {
        CharSequence => "java.lang.CharSequence",
        ClipDescription => "android.content.ClipDescription"
    },
    methods {
        static fn new_plain_text(label: CharSequence, text: CharSequence) -> ClipData,
        fn get_description() -> ClipDescription
    }
}

jni::bind_java_type! {
    ClipDescription => "android.content.ClipDescription",
    type_map {
        PersistableBundle => "android.os.PersistableBundle"
    },
    methods {
        fn set_extras(extras: PersistableBundle)
    }
}

jni::bind_java_type! {
    PersistableBundle => "android.os.PersistableBundle",
    constructors {
        fn new()
    },
    methods {
        fn put_boolean(key: JString, value: bool)
    }
}

jni::bind_java_type! {
    CharSequence => "java.lang.CharSequence"
}

jni::bind_java_type! {
    Looper => "android.os.Looper",
    methods {
        static fn my_looper() -> Looper,
        static fn prepare()
    }
}

/// The thread gets a Looper first: the clipboard service makes a Handler when it is created, and
/// a thread without a Looper cannot.
fn ensure_looper(env: &mut Env<'_>) -> Result<(), jni::errors::Error> {
    if Looper::my_looper(env)?.is_null() {
        Looper::prepare(env)?;
    }
    Ok(())
}

/// Runs `ask` with the activity's context and its clipboard service, on this thread.
fn with_clipboard<T>(
    ask: impl FnOnce(&mut Env<'_>, &Context<'_>, &ClipboardManager<'_>) -> Result<T, jni::errors::Error>,
) -> Result<T, jni::errors::Error> {
    with_activity(|env, activity| {
        ensure_looper(env)?;
        let context = env.as_cast::<Context>(activity)?;
        let context: &Context = &context;
        let name = Context::CLIPBOARD_SERVICE(env)?;
        let service = context.get_system_service(env, &name)?;
        if service.is_null() {
            return Err(jni::errors::Error::NullPtr("the clipboard service"));
        }
        let manager = env.as_cast::<ClipboardManager>(&service)?;
        let manager: &ClipboardManager = &manager;
        ask(env, context, manager)
    })
}

/// Puts `secret` on the clipboard and marks it sensitive, so Android keeps it out of previews.
///
/// # Errors
/// When the system does not take the clip.
pub fn write_secret(secret: &RecoveryKey) -> Result<(), jni::errors::Error> {
    with_clipboard(|env, _context, manager| {
        let label = env.new_string("")?;
        let label = env.as_cast::<CharSequence>(&label)?;
        let label: &CharSequence = &label;
        let text = env.new_string(secret.expose())?;
        let text = env.as_cast::<CharSequence>(&text)?;
        let text: &CharSequence = &text;
        let clip = ClipData::new_plain_text(env, label, text)?;
        let description = clip.get_description(env)?;
        let extras = PersistableBundle::new(env)?;
        let key = env.new_string(IS_SENSITIVE)?;
        extras.put_boolean(env, &key, true)?;
        description.set_extras(env, &extras)?;
        manager.set_primary_clip(env, &clip)
    })
}
