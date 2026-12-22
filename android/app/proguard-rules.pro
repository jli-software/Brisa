# Called from Rust through JNI: R8 sees no use of it. Missing, the first
# HTTPS request fails – only in the minified build.
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class brisa.core.Tls { *; }

# JNA finds its own classes and the generated ones by reflection.
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.** { *; }
-keep class brisa.core.** { *; }
