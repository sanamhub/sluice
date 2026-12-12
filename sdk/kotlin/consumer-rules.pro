# JNA and the generated bindings are reached by reflection and by name from native code, so an
# app's R8 pass must keep them whole.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class com.sluicedrop.sluice.** { *; }
-dontwarn java.awt.**
