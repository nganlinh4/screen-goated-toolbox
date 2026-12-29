# kotlinx.serialization consumer rules from the library JAR handle @Serializable
# classes conditionally via -if rules; only suppress benign annotation notes.
-dontnote kotlinx.serialization.AnnotationsKt

# OkHttp — optional platform-specific classes
-dontwarn okhttp3.internal.platform.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
