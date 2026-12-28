# UniFFI's generated Kotlin bindings call Rust through JNA and use reflection for
# structure fields and callback vtables. Keep their generated API and metadata
# stable when the release build is minified.
-keep class uniffi.sharely_ffi.** { *; }

# JNA resolves native libraries, functions, structures and callbacks by name.
# Keep the bridge types intact in the minified release APK.
-keep class com.sun.jna.** { *; }
-keep interface com.sun.jna.** { *; }

# JNA can also draw on desktop windows (AWT), which Android does not have. The app never
# calls that part.
-dontwarn java.awt.**
