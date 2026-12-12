import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Optional release signing: android/key.properties (git-ignored) or env vars
// (CI secrets). Keys: storeFile, storePassword, keyAlias, keyPassword.
val keystoreProperties = Properties().apply {
    val file = rootProject.file("key.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}

fun releaseSigning(property: String, env: String): String? =
    keystoreProperties.getProperty(property)?.takeIf { it.isNotBlank() }
        ?: System.getenv(env)?.takeIf { it.isNotBlank() }

android {
    namespace = "app.phoenix.player"
    // Newest stable Android SDK and NDK (Flutter's defaults lag behind: 36 / NDK 28).
    // The release workflow installs the NDK version named here.
    compileSdk = 37
    ndkVersion = "30.0.16248370"

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "app.phoenix.player"
        minSdk = flutter.minSdkVersion
        targetSdk = 37
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        create("release") {
            val storePath = releaseSigning("storeFile", "PHOENIX_KEYSTORE_PATH")
            if (storePath != null) {
                storeFile = file(storePath)
                storePassword = releaseSigning("storePassword", "PHOENIX_KEYSTORE_PASSWORD")
                keyAlias = releaseSigning("keyAlias", "PHOENIX_KEY_ALIAS")
                keyPassword = releaseSigning("keyPassword", "PHOENIX_KEY_PASSWORD")
            }
        }
    }

    // Cast conversion: ffmpeg and ffprobe, built by tools/build-ffmpeg-android.sh into the
    // git-ignored third_party/ffmpeg/android/<abi>/ as libffmpeg.so / libffprobe.so.
    // Without them the app casts the original file only. Android runs an app's programs
    // only from its extracted native library folder, hence the legacy packaging.
    sourceSets {
        getByName("main") {
            jniLibs.directories.add(rootProject.file("../../third_party/ffmpeg/android").path)
        }
    }
    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }

    buildTypes {
        release {
            // A stable release key lets a new APK install over the old one.
            // Without one (no key.properties / env vars) fall back to the
            // debug key so a local `flutter build apk --release` still works.
            val release = signingConfigs.getByName("release")
            signingConfig = if (release.storeFile != null) release else signingConfigs.getByName("debug")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

dependencies {
    // TV home screen Watch Next row (Apache-2.0).
    implementation("androidx.tvprovider:tvprovider:1.1.0")
}
