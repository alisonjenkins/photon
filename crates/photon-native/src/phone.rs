//! The Android activity, for the parts of the app that ask something of the phone.
//!
//! The binary hands it over once at the start; everything else goes through [`with_activity`].

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use jni::errors::Error;
use jni::objects::JString;
use jni::refs::Global;
use jni::{Env, JavaVM};
use tokio::sync::oneshot;

use crate::permission_question::Question;

jni::bind_java_type! {
    ApplicationInfo => "android.content.pm.ApplicationInfo",
    fields {
        native_library_dir: JString,
    }
}

jni::bind_java_type! {
    pub Activity => "android.app.Activity",
    type_map {
        ApplicationInfo => "android.content.pm.ApplicationInfo",
    },
    methods {
        fn check_self_permission(permission: JString) -> jint,
        fn get_application_info() -> ApplicationInfo,
        fn has_window_focus() -> jboolean,
        fn is_destroyed() -> jboolean,
        fn move_task_to_back(non_root: jboolean) -> jboolean,
        fn request_permissions(permissions: JString[], request_code: jint),
    }
}

static ACTIVITY: OnceLock<(JavaVM, Global<Activity<'static>>)> = OnceLock::new();

/// `PackageManager.PERMISSION_GRANTED`.
const GRANTED: i32 = 0;

/// Something the person has to allow before the app may use it. Each one is in the manifest too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// The picture from a camera.
    Camera,
    /// Sound from the microphone.
    Microphone,
    /// Notices from the app. A phone older than Android 13 does not know this one: it says no
    /// to it, and shows notices all the same.
    Notifications,
}

impl Permission {
    const fn name(self) -> &'static str {
        match self {
            Self::Camera => "android.permission.CAMERA",
            Self::Microphone => "android.permission.RECORD_AUDIO",
            Self::Notifications => "android.permission.POST_NOTIFICATIONS",
        }
    }
}

/// Keep the activity for the rest of the run. The first one stays: the process ends with it.
///
/// # Errors
/// When Java has no memory for another reference.
///
/// # Safety
/// `vm` is this process's `JavaVM*`, and `activity` a live JNI reference to an
/// `android.app.Activity`.
#[allow(unsafe_code)]
pub unsafe fn set_activity(vm: *mut c_void, activity: *mut c_void) -> Result<(), Error> {
    // SAFETY: the caller's promise.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    let kept = vm.attach_current_thread(|env| -> Result<_, Error> {
        let activity: jni::sys::jobject = activity.cast();
        // SAFETY: the caller's promise; the cast only borrows the reference.
        let activity = unsafe { env.as_cast_raw::<Global<Activity>>(&activity) }?;
        env.new_global_ref(&*activity)
    })?;
    let _ = ACTIVITY.set((vm, kept));
    crate::decoder_program::announce();
    Ok(())
}

/// The folder the installer unpacked the app's native code to.
///
/// # Errors
/// When the system does not answer.
pub(crate) fn native_library_dir() -> Result<String, Error> {
    with_activity(|env, activity| {
        let info = activity.get_application_info(env)?;
        let directory = info.native_library_dir(env)?;
        directory.try_to_string(env)
    })
}

/// Run `ask` with the activity, on the thread that called.
///
/// # Errors
/// When `ask` fails, a Java exception included, or there is no activity.
pub fn with_activity<T>(
    ask: impl FnOnce(&mut Env<'_>, &Activity<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let (vm, activity) = ACTIVITY
        .get()
        .ok_or(Error::NullPtr("the app has no activity"))?;
    vm.attach_current_thread(|env| ask(env, activity))
}

/// Whether the person has allowed `permission`.
///
/// # Errors
/// When the system does not answer.
pub fn is_allowed(permission: Permission) -> Result<bool, Error> {
    with_activity(|env, activity| {
        let name = env.new_string(permission.name())?;
        Ok(activity.check_self_permission(env, &name)? == GRANTED)
    })
}

/// Have the system ask the person for `permission`, without waiting for the answer. [`allow`]
/// waits.
///
/// # Errors
/// When the system does not take the question.
pub fn ask_for(permission: Permission) -> Result<(), Error> {
    with_activity(|env, activity| {
        let name = env.new_string(permission.name())?;
        let names = env.new_object_type_array::<JString>(1, &name)?;
        activity.request_permissions(env, &names, 0)
    })
}

/// Whether the person allows `permission`, asking them and waiting for the answer when they have
/// not said yet.
///
/// # Errors
/// When the system does not answer, or does not take the question.
pub(crate) async fn allow(permission: Permission) -> Result<bool, Error> {
    if is_allowed(permission)? {
        return Ok(true);
    }
    let (answered, answer) = oneshot::channel();
    // A thread of its own: the wait is as long as the person takes.
    std::thread::Builder::new()
        .name("photon-permission".to_owned())
        .spawn(move || {
            // Nobody waits for the answer once what asked is gone.
            let _ = answered.send(ask_and_wait(permission));
        })
        .map_err(|error| {
            tracing::warn!(%error, "no thread to wait for the person's answer on");
            Error::NullPtr("no thread to ask on")
        })?;
    answer
        .await
        .unwrap_or(Err(Error::NullPtr("the question was dropped")))
}

/// [`allow`], on the thread that called.
fn ask_and_wait(permission: Permission) -> Result<bool, Error> {
    /// How often to look for the answer, only while the question is up.
    const LOOK_EVERY: Duration = Duration::from_millis(200);
    /// The system refuses a second question while one is up.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    if is_allowed(permission)? {
        return Ok(true);
    }
    ask_for(permission)?;
    let (asked, mut question) = (Instant::now(), Question::default());
    loop {
        std::thread::sleep(LOOK_EVERY);
        // The focus first: a yes given between the two looks is then not taken for a no.
        let focused = with_activity(|env, activity| activity.has_window_focus(env))?;
        let allowed = is_allowed(permission)?;
        if let Some(answer) = question.answer(allowed, focused, asked.elapsed()) {
            if answer && permission == Permission::Microphone {
                crate::call_service::renew();
            }
            return Ok(answer);
        }
    }
}

/// Put the app behind the home screen without ending it.
///
/// # Errors
/// When the system refuses.
pub fn to_background() -> Result<(), Error> {
    with_activity(|env, activity| {
        activity.move_task_to_back(env, true)?;
        Ok(())
    })
}

/// Whether the system has ended the activity. Without an answer it has not.
#[must_use]
pub fn is_over() -> bool {
    with_activity(|env, activity| activity.is_destroyed(env)).unwrap_or_else(|error| {
        tracing::warn!(%error, "the phone did not say whether the activity has ended");
        false
    })
}
