//! Access the clipboard.
use crate::core::clipboard::{Content, Error, Kind};

pub use platform::*;

impl Default for Clipboard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod platform {
    use super::*;

    use std::sync::{Arc, Mutex};
    use std::thread;

    /// A buffer for short-term storage and transfer within and between
    /// applications.
    pub struct Clipboard {
        state: State,
    }

    enum State {
        Connected {
            clipboard: Arc<Mutex<arboard::Clipboard>>,
        },
        Unavailable,
    }

    impl Clipboard {
        /// Creates a new [`Clipboard`] for the given window.
        pub fn new() -> Self {
            let clipboard = arboard::Clipboard::new();

            let state = match clipboard {
                Ok(clipboard) => State::Connected {
                    clipboard: Arc::new(Mutex::new(clipboard)),
                },
                Err(_) => State::Unavailable,
            };

            Clipboard { state }
        }

        /// Reads the current content of the [`Clipboard`] as text.
        pub fn read(
            &self,
            kind: Kind,
            callback: impl FnOnce(Result<Content, Error>) + Send + 'static,
        ) {
            let State::Connected { clipboard } = &self.state else {
                callback(Err(Error::ClipboardUnavailable));
                return;
            };

            let clipboard = clipboard.clone();

            let _ = thread::spawn(move || {
                let Ok(mut clipboard) = clipboard.lock() else {
                    callback(Err(Error::ClipboardUnavailable));
                    return;
                };

                let get = clipboard.get();

                let result = match kind {
                    Kind::Text => get.text().map(Content::Text),
                    Kind::Html => get.html().map(Content::Html),
                    #[cfg(feature = "image")]
                    Kind::Image => get.image().map(|image| {
                        let rgba = crate::core::Bytes::from_owner(image.bytes);
                        let size = crate::core::Size {
                            width: image.width as u32,
                            height: image.height as u32,
                        };

                        Content::Image(crate::core::clipboard::Image { rgba, size })
                    }),
                    Kind::Files => get.file_list().map(Content::Files),
                    kind => {
                        log::warn!("unsupported clipboard kind: {kind:?}");

                        Err(arboard::Error::ContentNotAvailable)
                    }
                }
                .map_err(to_error);

                callback(result);
            });
        }

        /// Writes the given text contents to the [`Clipboard`].
        pub fn write(
            &mut self,
            content: Content,
            callback: impl FnOnce(Result<(), Error>) + Send + 'static,
        ) {
            let State::Connected { clipboard } = &self.state else {
                callback(Err(Error::ClipboardUnavailable));
                return;
            };

            let clipboard = clipboard.clone();

            let _ = thread::spawn(move || {
                let Ok(mut clipboard) = clipboard.lock() else {
                    callback(Err(Error::ClipboardUnavailable));
                    return;
                };

                let set = clipboard.set();

                let result = match content {
                    Content::Text(text) => set.text(text),
                    Content::Html(html) => set.html(html, None),
                    #[cfg(feature = "image")]
                    Content::Image(image) => set.image(arboard::ImageData {
                        bytes: image.rgba.as_ref().into(),
                        width: image.size.width as usize,
                        height: image.size.height as usize,
                    }),
                    Content::Files(files) => set.file_list(&files),
                    content => {
                        log::warn!("unsupported clipboard content: {content:?}");

                        Err(arboard::Error::ClipboardNotSupported)
                    }
                }
                .map_err(to_error);

                callback(result);
            });
        }
    }

    fn to_error(error: arboard::Error) -> Error {
        match error {
            arboard::Error::ContentNotAvailable => Error::ContentNotAvailable,
            arboard::Error::ClipboardNotSupported => Error::ClipboardUnavailable,
            arboard::Error::ClipboardOccupied => Error::ClipboardOccupied,
            arboard::Error::ConversionFailure => Error::ConversionFailure,
            arboard::Error::Unknown { description } => Error::Unknown {
                description: Arc::new(description),
            },
            error => Error::Unknown {
                description: Arc::new(error.to_string()),
            },
        }
    }
}

// Photon change: arboard has no Android back end, so text goes through Android's
// ClipboardManager over JNI. photon-native cannot be a dependency of iced, so this has its own calls.
#[cfg(target_os = "android")]
mod platform {
    use super::*;

    /// A buffer for short-term storage and transfer within and between
    /// applications.
    pub struct Clipboard;

    impl Clipboard {
        /// Creates a new [`Clipboard`] for the given window.
        pub fn new() -> Self {
            Self
        }

        /// Reads the current content of the [`Clipboard`] as text.
        pub fn read(
            &self,
            kind: Kind,
            callback: impl FnOnce(Result<Content, Error>) + Send + 'static,
        ) {
            match kind {
                Kind::Text => {
                    let _ = std::thread::spawn(move || callback(android_text::read()));
                }
                _ => callback(Err(Error::ClipboardUnavailable)),
            }
        }

        /// Writes the given text contents to the [`Clipboard`].
        pub fn write(
            &mut self,
            content: Content,
            callback: impl FnOnce(Result<(), Error>) + Send + 'static,
        ) {
            match content {
                Content::Text(text) => {
                    let _ = std::thread::spawn(move || callback(android_text::write(&text)));
                }
                _ => callback(Err(Error::ClipboardUnavailable)),
            }
        }
    }

    /// The text clipboard, through `android.content.ClipboardManager`. Only Android's own
    /// classes are used, so no dex is needed. Clipboard text is never logged.
    // The bind macro writes its types without a lifetime; that is its style, not a mistake here.
    #[allow(elided_lifetimes_in_paths)]
    mod android_text {
        use crate::core::clipboard::{Content, Error};

        use std::sync::Arc;

        use jni::objects::JString;
        use jni::refs::Global;
        use jni::{Env, JavaVM, jni_sig, jni_str};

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
                fn get_system_service(name: JString) -> JObject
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
                ClipItem => "android.content.ClipData$Item"
            },
            methods {
                static fn new_plain_text(label: CharSequence, text: CharSequence) -> ClipData,
                fn get_item_count() -> jint,
                fn get_item_at(index: jint) -> ClipItem
            }
        }

        jni::bind_java_type! {
            ClipItem => "android.content.ClipData$Item",
            type_map {
                CharSequence => "java.lang.CharSequence"
            },
            methods {
                fn get_text() -> CharSequence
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

        fn jni_failed(error: jni::errors::Error) -> Error {
            Error::Unknown {
                description: Arc::new(error.to_string()),
            }
        }

        /// The thread gets a Looper first: the clipboard service makes a Handler when it is
        /// created, and a thread without a Looper cannot.
        fn ensure_looper(env: &mut Env<'_>) -> Result<(), jni::errors::Error> {
            if Looper::my_looper(env)?.is_null() {
                Looper::prepare(env)?;
            }
            Ok(())
        }

        /// Runs `ask` with the clipboard service, on this thread.
        #[allow(unsafe_code)]
        fn with_manager<T>(
            ask: impl FnOnce(&mut Env<'_>, &ClipboardManager<'_>) -> Result<T, jni::errors::Error>,
        ) -> Result<T, Error> {
            let app = crate::android::app().ok_or(Error::ClipboardUnavailable)?;
            // SAFETY: android-activity's pointer to this process's JavaVM, which lives as long as
            // the process does.
            let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
            let activity: jni::sys::jobject = app.activity_as_ptr().cast();
            vm.attach_current_thread(|env| {
                ensure_looper(env)?;
                // SAFETY: the activity is the global reference android-activity keeps for the
                // whole run. The cast only borrows it, so it is never deleted here.
                let context = unsafe { env.as_cast_raw::<Global<Context>>(&activity) }?;
                let context: &Context = &context;
                let name = Context::CLIPBOARD_SERVICE(env)?;
                let service = context.get_system_service(env, &name)?;
                if service.is_null() {
                    return Err(jni::errors::Error::NullPtr("the clipboard service"));
                }
                let manager = env.as_cast::<ClipboardManager>(&service)?;
                let manager: &ClipboardManager = &manager;
                ask(env, manager)
            })
            .map_err(jni_failed)
        }

        pub(super) fn read() -> Result<Content, Error> {
            let text = with_manager(|env, manager| {
                let clip = manager.get_primary_clip(env)?;
                if clip.is_null() || clip.get_item_count(env)? < 1 {
                    return Ok(None);
                }
                let item = clip.get_item_at(env, 0)?;
                let text = item.get_text(env)?;
                if text.is_null() {
                    return Ok(None);
                }
                // A copied text may be styled: its toString is the plain text.
                let text = env
                    .call_method(
                        &text,
                        jni_str!("toString"),
                        jni_sig!("()Ljava/lang/String;"),
                        &[],
                    )?
                    .l()?;
                let text = env.as_cast::<JString>(&text)?;
                Ok(Some(text.try_to_string(env)?))
            })?;
            text.map(Content::Text).ok_or(Error::ContentNotAvailable)
        }

        pub(super) fn write(text: &str) -> Result<(), Error> {
            with_manager(|env, manager| {
                let label = env.new_string("")?;
                let label = env.as_cast::<CharSequence>(&label)?;
                let label: &CharSequence = &label;
                let text = env.new_string(text)?;
                let text = env.as_cast::<CharSequence>(&text)?;
                let text: &CharSequence = &text;
                let clip = ClipData::new_plain_text(env, label, text)?;
                manager.set_primary_clip(env, &clip)
            })
        }
    }
}

// Photon change: text goes to and comes from the page's clipboard. It was a stub.
#[cfg(target_arch = "wasm32")]
mod platform {
    use super::*;

    use std::sync::Arc;
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    /// A buffer for short-term storage and transfer within and between
    /// applications.
    pub struct Clipboard;

    impl Clipboard {
        /// Creates a new [`Clipboard`] for the given window.
        pub fn new() -> Self {
            Self
        }

        /// Reads the current content of the [`Clipboard`] as text.
        ///
        /// The browser may ask the user first.
        pub fn read(
            &self,
            kind: Kind,
            callback: impl FnOnce(Result<Content, Error>) + 'static,
        ) {
            let clipboard = match kind {
                Kind::Text => of_page(),
                _ => None,
            };

            let Some(clipboard) = clipboard else {
                callback(Err(Error::ClipboardUnavailable));
                return;
            };

            spawn_local(async move {
                let read = JsFuture::from(clipboard.read_text()).await;

                callback(match read {
                    Ok(text) => text
                        .as_string()
                        .map(Content::Text)
                        .ok_or(Error::ContentNotAvailable),
                    Err(error) => Err(refused(&error)),
                });
            });
        }

        /// Writes the given text contents to the [`Clipboard`].
        ///
        /// The browser may refuse, such as when the user has not just pressed something.
        pub fn write(
            &mut self,
            content: Content,
            callback: impl FnOnce(Result<(), Error>) + 'static,
        ) {
            let (Content::Text(text), Some(clipboard)) = (content, of_page()) else {
                callback(Err(Error::ClipboardUnavailable));
                return;
            };

            spawn_local(async move {
                let written = JsFuture::from(clipboard.write_text(&text)).await;

                callback(written.map(drop).map_err(|error| refused(&error)));
            });
        }
    }

    /// The page's clipboard. A page that did not come over HTTPS has none.
    fn of_page() -> Option<web_sys::Clipboard> {
        web_sys::window()
            .filter(web_sys::Window::is_secure_context)
            .map(|window| window.navigator().clipboard())
    }

    fn refused(error: &wasm_bindgen_futures::wasm_bindgen::JsValue) -> Error {
        Error::Unknown {
            description: Arc::new(format!("{error:?}")),
        }
    }
}
