# Rust calls into these classes by name, so R8 must keep them as they are.
-keep class app.omniclock.** { *; }
# Slint's own helper is loaded at run time from its dex inside the native library.
-keep class SlintAndroidJavaHelper { *; }
-keep class dev.slint.** { *; }
