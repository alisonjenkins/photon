//! The clipboard on Android, through `android.content.ClipboardManager` over JNI. Only Android's
//! own classes are used, so no dex is needed. Clipboard contents are never logged.

use jni::Env;

use photon_api::encryption::RecoveryKey;

use super::extension;
use crate::phone::with_activity;

/// Android 13's hint that a clip is sensitive. The string, not the constant: the constant only
/// exists from API 33, and an older phone would fail to link it.
const IS_SENSITIVE: &str = "android.content.extra.IS_SENSITIVE";

jni::bind_java_type! {
    Context => "android.content.Context",
    type_map {
        ClipboardManager => "android.content.ClipboardManager",
        ContentResolver => "android.content.ContentResolver"
    },
    fields {
        #[allow(non_snake_case)]
        static CLIPBOARD_SERVICE: JString
    },
    methods {
        fn get_system_service(name: JString) -> jni::objects::JObject,
        fn get_content_resolver() -> ContentResolver
    }
}

jni::bind_java_type! {
    ClipboardManager => "android.content.ClipboardManager",
    type_map {
        ClipData => "android.content.ClipData"
    },
    methods {
        fn get_primary_clip() -> ClipData,
        fn set_primary_clip(clip: ClipData)
    }
}

jni::bind_java_type! {
    ClipData => "android.content.ClipData",
    type_map {
        CharSequence => "java.lang.CharSequence",
        ClipDescription => "android.content.ClipDescription",
        ClipItem => "android.content.ClipData$Item"
    },
    methods {
        static fn new_plain_text(label: CharSequence, text: CharSequence) -> ClipData,
        fn get_description() -> ClipDescription,
        fn get_item_count() -> jint,
        fn get_item_at(index: jint) -> ClipItem
    }
}

jni::bind_java_type! {
    ClipDescription => "android.content.ClipDescription",
    type_map {
        PersistableBundle => "android.os.PersistableBundle"
    },
    methods {
        fn get_mime_type_count() -> jint,
        fn get_mime_type(index: jint) -> JString,
        fn set_extras(extras: PersistableBundle)
    }
}

jni::bind_java_type! {
    ClipItem => "android.content.ClipData$Item",
    type_map {
        Uri => "android.net.Uri"
    },
    methods {
        fn get_uri() -> Uri
    }
}

jni::bind_java_type! {
    Uri => "android.net.Uri",
    methods {
        fn get_scheme() -> JString
    }
}

jni::bind_java_type! {
    ContentResolver => "android.content.ContentResolver",
    type_map {
        Uri => "android.net.Uri",
        InputStream => "java.io.InputStream"
    },
    methods {
        fn open_input_stream(uri: Uri) -> InputStream
    }
}

jni::bind_java_type! {
    InputStream => "java.io.InputStream",
    methods {
        fn read(buffer: jbyte[], offset: jint, length: jint) -> jint,
        fn close()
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

/// How much is read from the stream at a time.
const CHUNK: usize = 64 * 1024;

/// The first picture's media type, such as `image/png`; None when the clip has none.
fn picture_type(
    env: &mut Env<'_>,
    description: &ClipDescription<'_>,
) -> Result<Option<String>, jni::errors::Error> {
    for index in 0..description.get_mime_type_count(env)? {
        let kind = description.get_mime_type(env, index)?;
        if kind.is_null() {
            continue;
        }
        let kind = kind.try_to_string(env)?;
        if kind.starts_with("image/") {
            return Ok(Some(kind));
        }
    }
    Ok(None)
}

/// The stream's bytes, until the end or until they pass `limit`, which the caller then refuses.
fn read_chunks(
    env: &mut Env<'_>,
    stream: &InputStream<'_>,
    limit: u64,
) -> Result<Vec<u8>, jni::errors::Error> {
    let buffer = env.new_byte_array(CHUNK)?;
    let length = i32::try_from(buffer.len(env)?).unwrap_or(i32::MAX);
    let mut bytes = Vec::new();
    loop {
        let read = stream.read(env, &buffer, 0, length)?;
        // The end of the stream is -1; the count is never more than `length`.
        let Ok(count) = usize::try_from(read) else {
            break;
        };
        let chunk = env.convert_byte_array(&buffer)?;
        let Some(part) = chunk.get(..count) else {
            break;
        };
        bytes.extend_from_slice(part);
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
            break;
        }
    }
    Ok(bytes)
}

/// Reads the stream and closes it, also after a failed read: a pending Java exception must be
/// cleared before the next call.
fn read_stream(
    env: &mut Env<'_>,
    stream: &InputStream<'_>,
    limit: u64,
) -> Result<Vec<u8>, jni::errors::Error> {
    let read = read_chunks(env, stream, limit);
    if read.is_err() {
        env.exception_clear();
    }
    let close = stream.close(env);
    if close.is_err() {
        env.exception_clear();
    }
    read.and_then(|bytes| close.map(|()| bytes))
}

/// The clipboard's first picture as a file name and its bytes, read up to a little past `limit`
/// (the caller refuses it when it is over). `Ok(None)` when the clip holds no picture, or its
/// URI is not a `content` one.
///
/// # Errors
/// When the system does not answer, or the stream cannot be read.
pub fn read_picture(limit: u64) -> Result<Option<(String, Vec<u8>)>, jni::errors::Error> {
    with_clipboard(|env, context, manager| {
        let clip = manager.get_primary_clip(env)?;
        if clip.is_null() {
            return Ok(None);
        }
        let description = clip.get_description(env)?;
        let Some(kind) = picture_type(env, &description)? else {
            return Ok(None);
        };
        if clip.get_item_count(env)? < 1 {
            return Ok(None);
        }
        let item = clip.get_item_at(env, 0)?;
        let uri = item.get_uri(env)?;
        if uri.is_null() {
            return Ok(None);
        }
        let scheme = uri.get_scheme(env)?;
        if scheme.is_null() {
            return Ok(None);
        }
        if scheme.try_to_string(env)? != "content" {
            return Ok(None);
        }
        let resolver = context.get_content_resolver(env)?;
        let stream = resolver.open_input_stream(env, &uri)?;
        if stream.is_null() {
            return Ok(None);
        }
        let bytes = read_stream(env, &stream, limit)?;
        Ok(Some((format!("image.{}", extension(&kind)), bytes)))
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
