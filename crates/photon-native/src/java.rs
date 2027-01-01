//! The Java classes of Android that more than one module calls, and what they are used for.

use jni::Env;
use jni::errors::Error;

jni::bind_java_type! {
    pub AContext => "android.content.Context",
    type_map {
        AResources => "android.content.res.Resources",
        APackageManager => "android.content.pm.PackageManager",
        AIntent => "android.content.Intent",
        AComponentName => "android.content.ComponentName",
    },
    methods {
        fn check_self_permission(permission: JString) -> jint,
        fn get_system_service(name: JString) -> JObject,
        fn get_package_name() -> JString,
        fn get_resources() -> AResources,
        fn get_package_manager() -> APackageManager,
        fn start_service(intent: AIntent) -> AComponentName,
        fn stop_service(intent: AIntent) -> jboolean,
    }
}

jni::bind_java_type! {
    pub AComponentName => "android.content.ComponentName",
}

jni::bind_java_type! {
    pub AResources => "android.content.res.Resources",
    methods {
        fn get_identifier(name: JString, def_type: JString, def_package: JString) -> jint,
    }
}

jni::bind_java_type! {
    pub AIntent => "android.content.Intent",
    constructors {
        fn new_intent()
    },
    methods {
        fn set_class_name(package: JString, class: JString) -> AIntent,
    }
}

jni::bind_java_type! {
    pub APackageManager => "android.content.pm.PackageManager",
    type_map {
        AIntent => "android.content.Intent"
    },
    methods {
        fn get_launch_intent_for_package(package: JString) -> AIntent,
    }
}

jni::bind_java_type! {
    pub APendingIntent => "android.app.PendingIntent",
    type_map {
        AContext => "android.content.Context",
        AIntent => "android.content.Intent"
    },
    methods {
        static fn get_activity(context: AContext, request_code: jint, intent: AIntent, flags: jint) -> APendingIntent,
    }
}

jni::bind_java_type! {
    pub ACharSequence => "java.lang.CharSequence",
}

jni::bind_java_type! {
    pub ANotification => "android.app.Notification",
}

jni::bind_java_type! {
    pub ANotificationChannel => "android.app.NotificationChannel",
    type_map {
        ACharSequence => "java.lang.CharSequence"
    },
    constructors {
        fn new_channel(id: JString, name: ACharSequence, importance: jint)
    }
}

jni::bind_java_type! {
    pub ANotificationManager => "android.app.NotificationManager",
    type_map {
        ANotificationChannel => "android.app.NotificationChannel",
        ANotification => "android.app.Notification"
    },
    methods {
        fn create_notification_channel(channel: ANotificationChannel),
        fn notify(tag: JString, id: jint, notification: ANotification),
    }
}

jni::bind_java_type! {
    pub ANotificationBuilder => "android.app.Notification$Builder",
    type_map {
        AContext => "android.content.Context",
        ACharSequence => "java.lang.CharSequence",
        APendingIntent => "android.app.PendingIntent",
        ANotification => "android.app.Notification"
    },
    constructors {
        fn new_builder(context: AContext, channel_id: JString)
    },
    methods {
        fn set_small_icon(icon: jint) -> ANotificationBuilder,
        fn set_content_title(title: ACharSequence) -> ANotificationBuilder,
        fn set_content_text(text: ACharSequence) -> ANotificationBuilder,
        fn set_content_intent(intent: APendingIntent) -> ANotificationBuilder,
        fn set_auto_cancel(on: jboolean) -> ANotificationBuilder,
        fn set_ongoing(on: jboolean) -> ANotificationBuilder,
        fn build() -> ANotification,
    }
}

/// `Context.NOTIFICATION_SERVICE`.
const NOTIFICATION_SERVICE: &str = "notification";
/// `PendingIntent.FLAG_IMMUTABLE`, which Android 12 and later require.
const FLAG_IMMUTABLE: i32 = 0x0400_0000;
/// The request code of the tap's `PendingIntent`: every tap does the same.
const TAP_REQUEST: i32 = 0;
/// The system's small icon: a monochrome chat glyph, until the app has its own.
const SMALL_ICON: &str = "stat_notify_chat";
const SMALL_ICON_PACKAGE: &str = "android";
const DRAWABLE: &str = "drawable";

pub fn notification_manager<'local>(
    env: &mut Env<'local>,
    context: &AContext<'_>,
) -> Result<ANotificationManager<'local>, Error> {
    let name = env.new_string(NOTIFICATION_SERVICE)?;
    let service = context.get_system_service(env, &name)?;
    env.cast_local::<ANotificationManager>(service)
}

/// The id of the icon every notification of the app carries; Android refuses one without.
pub fn small_icon(env: &mut Env<'_>, context: &AContext<'_>) -> Result<i32, Error> {
    let resources = context.get_resources(env)?;
    let name = env.new_string(SMALL_ICON)?;
    let def_type = env.new_string(DRAWABLE)?;
    let def_package = env.new_string(SMALL_ICON_PACKAGE)?;
    resources.get_identifier(env, &name, &def_type, &def_package)
}

/// What a tap on a notification does: bring the app to the front.
pub fn open_the_app<'local>(
    env: &mut Env<'local>,
    context: &AContext<'_>,
) -> Result<APendingIntent<'local>, Error> {
    let package_manager = context.get_package_manager(env)?;
    let package = context.get_package_name(env)?;
    let launch = package_manager.get_launch_intent_for_package(env, &package)?;
    if launch.is_null() {
        return Err(Error::NullPtr("the app has no launch activity"));
    }
    APendingIntent::get_activity(env, context, TAP_REQUEST, &launch, FLAG_IMMUTABLE)
}
