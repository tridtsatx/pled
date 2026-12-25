# Keep JNA classes, callbacks, and structures used by UniFFI Kotlin bindings.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keepclassmembers class * extends com.sun.jna.Structure {
    <fields>;
    <init>(...);
    @com.sun.jna.Structure$FieldOrder *;
}
-keep class uniffi.pled_harness_remote_ffi.** { *; }
-keep class sh.pled.rc.security.KeyVaultImpl { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**
