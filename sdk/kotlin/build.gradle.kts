// The Android library that carries Sluice: the Kotlin UniFFI generates and the native library for
// four ABIs. build-aar.sh writes both into src/main before Gradle runs; neither is checked in.

buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        // AGP compiles Kotlin itself since 9.0 and brings KGP 2.2.10; this picks the current one.
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:2.5.0")
    }
}

plugins {
    id("com.android.library") version "9.5.3"
}

android {
    namespace = "com.sluicedrop.sluice"
    compileSdk = 36

    defaultConfig {
        // Android 7.0, the oldest release JNA and the NDK's API 24 libraries both serve.
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    // UniFFI's Kotlin calls the library through JNA. The AAR form carries JNA's own native
    // dispatcher for each Android ABI.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // The unit tests run on the host JVM, which needs the jar and its host dispatcher.
    testImplementation("net.java.dev.jna:jna:5.19.1")
    testImplementation("junit:junit:4.13.2")
}

// The unit tests load the host build of the library, `cargo build -p sluice-uniffi --release`.
tasks.withType<Test>().configureEach {
    systemProperty("jna.library.path", rootProject.file("../../target/release").absolutePath)
}
