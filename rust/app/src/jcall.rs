//! Short forms for calling Android's Java API through JNI.
//!
//! Every call names the Java class it belongs to. At run time the object's own class is
//! used, so the name is not needed there, but it makes each call readable and lets
//! `tools/jni-check` check every class, method and signature against the Android SDK.

/// Instance method: `call!(env, obj, "java/class", "name", "(sig)R", args...)`.
macro_rules! call {
    ($env:expr, $obj:expr, $class:literal, $name:literal, $sig:literal $(, $arg:expr)* $(,)?) => {
        $env.call_method(
            $obj,
            ::jni::jni_str!($name),
            ::jni::jni_sig!($sig),
            &[$(::jni::objects::JValue::from($arg)),*],
        )
    };
}

/// Static method: `scall!(env, "java/class", "name", "(sig)R", args...)`.
macro_rules! scall {
    ($env:expr, $class:literal, $name:literal, $sig:literal $(, $arg:expr)* $(,)?) => {
        $env.call_static_method(
            ::jni::jni_str!($class),
            ::jni::jni_str!($name),
            ::jni::jni_sig!($sig),
            &[$(::jni::objects::JValue::from($arg)),*],
        )
    };
}

/// Constructor: `new!(env, "java/class", "(sig)V", args...)`.
macro_rules! new {
    ($env:expr, $class:literal, $sig:literal $(, $arg:expr)* $(,)?) => {
        $env.new_object(
            ::jni::jni_str!($class),
            ::jni::jni_sig!($sig),
            &[$(::jni::objects::JValue::from($arg)),*],
        )
    };
}

/// Instance field: `field!(env, obj, "java/class", "name", "I")`.
macro_rules! field {
    ($env:expr, $obj:expr, $class:literal, $name:literal, $sig:literal) => {
        $env.get_field($obj, ::jni::jni_str!($name), ::jni::jni_sig!($sig))
    };
}

/// Static field: `sfield!(env, "java/class", "name", "I")`.
macro_rules! sfield {
    ($env:expr, $class:literal, $name:literal, $sig:literal) => {
        $env.get_static_field(
            ::jni::jni_str!($class),
            ::jni::jni_str!($name),
            ::jni::jni_sig!($sig),
        )
    };
}
