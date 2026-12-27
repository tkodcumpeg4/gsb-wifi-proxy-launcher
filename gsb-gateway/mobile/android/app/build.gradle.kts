plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.gsb.gateway"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.gsb.gateway"
        minSdk = 26
        targetSdk = 36
        versionCode = 3
        versionName = "0.3.0"
        // libgsbcore.so (Rust core), libgsbpanel.so (Rune screens) and
        // libgsbgateway.so (Go bridge, an executable) are built by
        // ../../build-android.sh into src/main/jniLibs.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // Phase 0: debug-signed so the APK installs from GitHub; a real
            // release key comes in phase 3.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // Rune's Android host, copied by build-android.sh from the pinned revision.
    sourceSets["main"].java.srcDir("src/rune/java")
    packaging {
        // Extract native libs to disk: libgsbgateway.so is run as a process.
        jniLibs { useLegacyPackaging = true }
    }
}

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}

dependencies {
    // Decodes the transfer QR code on the phone (ScanActivity).
    implementation("com.google.zxing:core:3.5.3")
}
