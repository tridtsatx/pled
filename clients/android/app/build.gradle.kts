import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val localProps = Properties().apply {
    val file = rootProject.file("local.properties")
    if (file.isFile) {
        file.inputStream().use(::load)
    }
}

fun releaseProp(envName: String, propName: String): String? =
    System.getenv(envName)?.takeIf { it.isNotBlank() }
        ?: (project.findProperty(propName) as? String)?.takeIf { it.isNotBlank() }
        ?: localProps.getProperty(propName)?.takeIf { it.isNotBlank() }

val releaseStoreFile = releaseProp("PLED_RELEASE_STORE_FILE", "pled.release.storeFile")
val releaseStorePassword = releaseProp("PLED_RELEASE_STORE_PASSWORD", "pled.release.storePassword")
val releaseKeyAlias = releaseProp("PLED_RELEASE_KEY_ALIAS", "pled.release.keyAlias")
val releaseKeyPassword = releaseProp("PLED_RELEASE_KEY_PASSWORD", "pled.release.keyPassword")
val hasReleaseSigning =
    releaseStoreFile != null &&
        releaseStorePassword != null &&
        releaseKeyAlias != null &&
        releaseKeyPassword != null

android {
    namespace = "sh.pled.rc"
    compileSdk = 35

    defaultConfig {
        applicationId = "sh.pled.rc"
        minSdk = 26
        targetSdk = 35
        versionCode = 2
        versionName = "1.3.1"

        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    sourceSets.getByName("main") {
        // Point directly at the generated UniFFI Kotlin output root so
        // `uniffi.pled_harness_remote_ffi.*` compiles in place without moving the generated file.
        kotlin.directories.add("src/main/java/sh/pled/rc/uniffi")
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = file(releaseStoreFile!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            // Never silently fall back to the debug keystore for release builds.
            signingConfig = if (hasReleaseSigning) signingConfigs.getByName("release") else null
        }
        create("optimized") {
            initWith(getByName("release"))
            isDebuggable = false
            isMinifyEnabled = true
            isShrinkResources = true
            // Local performance/sideload build using debug keystore so `adb install -r`
            // upgrades cleanly over existing dev installs; `release` remains strictly gated.
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += listOf("release", "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    testOptions {
        unitTests.isIncludeAndroidResources = false
    }

    packaging {
        resources {
            excludes += setOf(
                "/META-INF/{AL2.0,LGPL2.1}",
                "META-INF/INDEX.LIST",
            )
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.02.00")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.datastore:datastore-preferences:1.1.2")

    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.animation:animation")
    implementation("androidx.compose.material3:material3")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")

    // UniFFI Kotlin bindings depend on JNA (@aar bundles libjnidispatch.so for arm64-v8a).
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    testImplementation("net.java.dev.jna:jna:5.17.0")

    // QR scanning via cached ZXing artifacts (no CameraX dependency).
    implementation("com.google.zxing:core:3.5.4")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")

    testImplementation("junit:junit:4.13.2")
}

// Fail loudly if someone requests a release APK/AAB assembly without explicit release signing config.
tasks.configureEach {
    if (name == "assembleRelease" || name == "bundleRelease") {
        doFirst {
            if (!hasReleaseSigning) {
                throw GradleException(
                    "Release signing is not configured. Set PLED_RELEASE_STORE_FILE, " +
                        "PLED_RELEASE_STORE_PASSWORD, PLED_RELEASE_KEY_ALIAS, and " +
                        "PLED_RELEASE_KEY_PASSWORD (or matching pled.release.* properties). " +
                        "Debug keystore fallback is intentionally disabled.",
                )
            }
        }
    }
}
