//! The Android service that lets a call go on while the phone is locked or another app is in
//! front.
//!
//! Without it Android takes the microphone and the network from the app a few seconds after the
//! screen goes off, and the call ends. The service is the app's only Java class, written by
//! `photon-classgen`. All it does is call [`the hook`](Java_com_alisonjenkins_photon_CallService_onStartNative)
//! on the phone's UI thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use jni::errors::{Error, LogErrorAndDefault};
use jni::objects::JObject;
use jni::refs::Global;
use jni::{Env, EnvUnowned};
use photon_text::tr;

use crate::java::{
    ACharSequence, AContext, AIntent, ANotification, ANotificationBuilder, ANotificationChannel,
    notification_manager, open_the_app, small_icon,
};
use crate::phone::with_activity;

jni::bind_java_type! {
    AService => "android.app.Service",
    type_map {
        ANotification => "android.app.Notification",
    },
    methods {
        fn start_foreground(id: jint, notification: ANotification),
        fn stop_self(),
    }
}

// Apart from `AService`: a class is bound whole, and an older phone does not have this method.
jni::bind_java_type! {
    ATypedService => "android.app.Service",
    type_map {
        ANotification => "android.app.Notification",
    },
    methods {
        fn start_foreground(id: jint, notification: ANotification, service_type: jint),
    }
}

jni::bind_java_type! {
    AVersion => "android.os.Build$VERSION",
    fields {
        static sdk_int {
            sig = jint,
            name = "SDK_INT",
        },
    }
}

jni::bind_java_type! {
    APowerManager => "android.os.PowerManager",
    type_map {
        AWakeLock => "android.os.PowerManager$WakeLock",
    },
    methods {
        fn new_wake_lock(level_and_flags: jint, tag: JString) -> AWakeLock,
    }
}

jni::bind_java_type! {
    AWakeLock => "android.os.PowerManager$WakeLock",
    methods {
        fn acquire(),
        fn release(),
    }
}

/// The class `photon-classgen` writes. The full name, as the test app's package differs.
const SERVICE: &str = "com.alisonjenkins.photon.CallService";
/// `Context.POWER_SERVICE`.
const POWER_SERVICE: &str = "power";
/// `PowerManager.PARTIAL_WAKE_LOCK`: the processor runs on, the screen may go off.
const PARTIAL_WAKE_LOCK: i32 = 1;
/// The name the phone's battery page lists the lock under.
const WAKE_LOCK_TAG: &str = "photon:call";
/// `NotificationManager.IMPORTANCE_LOW`: shown, without a sound.
const IMPORTANCE_LOW: i32 = 2;
const CHANNEL: &str = "call-going-on";
/// Not zero, which Android refuses for a service.
const NOTICE_ID: i32 = 1;
const RECORD_AUDIO: &str = "android.permission.RECORD_AUDIO";
/// `PackageManager.PERMISSION_GRANTED`.
const GRANTED: i32 = 0;
/// `ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK`.
const MEDIA_PLAYBACK: i32 = 2;
/// `ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE`.
const MICROPHONE: i32 = 128;
/// Android 10, the first with service types, and Android 11, the first with the microphone's.
const FIRST_WITH_TYPES: i32 = 29;
const FIRST_WITH_MICROPHONE_TYPE: i32 = 30;

/// Whether a call is going on that the service should hold.
static IN_CALL: AtomicBool = AtomicBool::new(false);
/// Held while the service runs, so that the processor does not sleep with the screen.
static AWAKE: Mutex<Option<Global<AWakeLock<'static>>>> = Mutex::new(None);

/// A call began or ended. Returns at once.
pub fn set_in_call(in_call: bool) {
    if IN_CALL.swap(in_call, Ordering::AcqRel) != in_call {
        bring_up_to_date();
    }
}

/// The app came back to the front, or the microphone was allowed: a call's service is asked for
/// again, as Android may have refused it, or the microphone with it, before.
pub fn renew() {
    if IN_CALL.load(Ordering::Acquire) {
        bring_up_to_date();
    }
}

/// Starts or stops the service by [`IN_CALL`], on a thread of its own: the caller may hold the
/// core's locks.
fn bring_up_to_date() {
    /// One at a time, and each reads [`IN_CALL`] anew, so the last one leaves it right.
    static TURN: Mutex<()> = Mutex::new(());

    let spawned = std::thread::Builder::new()
        .name("call-service".to_owned())
        .spawn(|| {
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            let in_call = IN_CALL.load(Ordering::Acquire);
            if let Err(error) = if in_call { start() } else { stop() } {
                tracing::warn!(%error, in_call, "the call's service did not follow the call");
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the thread for the call's service");
    }
}

/// Not `startForegroundService`: that one ends the app if the service then cannot show its
/// notification, and the app is in front here anyway.
fn start() -> Result<(), Error> {
    with_activity(|env, activity| {
        let context = env.as_cast::<AContext>(activity)?;
        let intent = service_intent(env, &context)?;
        if context.start_service(env, &intent)?.is_null() {
            return Err(Error::NullPtr("the app has no call service"));
        }
        Ok(())
    })
}

fn stop() -> Result<(), Error> {
    let lock = AWAKE.lock().unwrap_or_else(PoisonError::into_inner).take();
    with_activity(|env, activity| {
        let context = env.as_cast::<AContext>(activity)?;
        let intent = service_intent(env, &context)?;
        context.stop_service(env, &intent)?;
        if let Some(lock) = lock {
            lock.release(env)?;
        }
        Ok(())
    })
}

fn service_intent<'local>(
    env: &mut Env<'local>,
    context: &AContext<'_>,
) -> Result<AIntent<'local>, Error> {
    let package = context.get_package_name(env)?;
    let class = env.new_string(SERVICE)?;
    let intent = AIntent::new_intent(env)?;
    intent.set_class_name(env, &package, &class)
}

/// Android made or started the service: show the notification that lets it stay, or stop it if no
/// call is going on.
#[allow(unsafe_code)]
// The name is the one the Java class looks for, and no other function has it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_alisonjenkins_photon_CallService_onStartNative<'caller>(
    mut unowned: EnvUnowned<'caller>,
    this: JObject<'caller>,
) {
    unowned
        .with_env(|env| -> Result<(), Error> {
            let service = env.cast_local::<AService>(this)?;
            // The call may have ended since the start was asked for.
            let stays = IN_CALL.load(Ordering::Acquire);
            // A Java exception left behind would end the app.
            if stays
                && let Err(error) = stay(env, &service)
                    .and_then(|()| keep_awake(env, &service))
                    .map_err(|error| env.exception_catch().err().unwrap_or(error))
            {
                tracing::warn!(%error, "the call's service could not stay");
                service.stop_self(env)?;
            } else if !stays {
                service.stop_self(env)?;
            }
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

/// Shows the notification and names what the service uses.
fn stay(env: &mut Env<'_>, service: &AService<'_>) -> Result<(), Error> {
    let notice = {
        let context = env.as_cast::<AContext>(service)?;
        call_notice(env, &context)?
    };
    let sdk = AVersion::sdk_int(env)?;
    if sdk < FIRST_WITH_TYPES {
        return service.start_foreground(env, NOTICE_ID, &notice);
    }
    let permission = env.new_string(RECORD_AUDIO)?;
    let granted = {
        let context = env.as_cast::<AContext>(service)?;
        context.check_self_permission(env, &permission)? == GRANTED
    };
    let service_type = service_type(sdk, granted);
    let typed = env.as_cast::<ATypedService>(service)?;
    typed.start_foreground(env, NOTICE_ID, &notice, service_type)?;
    tracing::info!(service_type, "the call goes on without the app in front");
    Ok(())
}

/// Android refuses the whole service when it names a microphone it may not use.
const fn service_type(sdk: i32, microphone_allowed: bool) -> i32 {
    if microphone_allowed && sdk >= FIRST_WITH_MICROPHONE_TYPE {
        MEDIA_PLAYBACK | MICROPHONE
    } else {
        MEDIA_PLAYBACK
    }
}

fn call_notice<'local>(
    env: &mut Env<'local>,
    context: &AContext<'_>,
) -> Result<ANotification<'local>, Error> {
    let manager = notification_manager(env, context)?;
    let id = env.new_string(CHANNEL)?;
    let name = env.new_string(tr!("Calls"))?;
    let name = env.cast_local::<ACharSequence>(name)?;
    let channel = ANotificationChannel::new_channel(env, &id, &name, IMPORTANCE_LOW)?;
    manager.create_notification_channel(env, &channel)?;

    let icon = small_icon(env, context)?;
    let tap = open_the_app(env, context)?;
    let title = env.new_string(tr!("In a call"))?;
    let title = env.cast_local::<ACharSequence>(title)?;
    let builder = ANotificationBuilder::new_builder(env, context, &id)?;
    let builder = builder.set_small_icon(env, icon)?;
    let builder = builder.set_content_title(env, &title)?;
    let builder = builder.set_content_intent(env, &tap)?;
    let builder = builder.set_ongoing(env, true)?;
    builder.build(env)
}

fn keep_awake(env: &mut Env<'_>, service: &AService<'_>) -> Result<(), Error> {
    let mut held = AWAKE.lock().unwrap_or_else(PoisonError::into_inner);
    if held.is_some() {
        return Ok(());
    }
    let context = env.as_cast::<AContext>(service)?;
    let name = env.new_string(POWER_SERVICE)?;
    let power = context.get_system_service(env, &name)?;
    let power = env.cast_local::<APowerManager>(power)?;
    let tag = env.new_string(WAKE_LOCK_TAG)?;
    let lock = power.new_wake_lock(env, PARTIAL_WAKE_LOCK, &tag)?;
    lock.acquire(env)?;
    *held = Some(env.new_global_ref(&lock)?);
    drop(held);
    Ok(())
}
