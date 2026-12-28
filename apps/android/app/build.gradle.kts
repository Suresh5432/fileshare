plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val androidVersionCode = System.getenv("SHARELY_ANDROID_VERSION_CODE")
    ?.let { value ->
        value.toIntOrNull()?.takeIf { it > 0 }
            ?: error("SHARELY_ANDROID_VERSION_CODE must be a positive integer, got '$value'")
    }
    ?: 1
val androidVersionName = System.getenv("SHARELY_ANDROID_VERSION_NAME")
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: "0.1.0"

// The app's own Firebase settings, for push wake-ups. They identify the project and are
// not secret. Without them the app builds and works, and looks for changes itself.
val fcmSettings = listOf("PROJECT_ID", "APP_ID", "API_KEY", "SENDER_ID").associate { name ->
    val value = System.getenv("SHARELY_FCM_$name")?.trim().orEmpty()
    check(value.all { it.isLetterOrDigit() || it in "-_:." }) { "SHARELY_FCM_$name has an unexpected character" }
    "FCM_$name" to value
}
check(fcmSettings.values.all { it.isEmpty() } || fcmSettings.values.none { it.isEmpty() }) {
    "Set all four SHARELY_FCM_* build settings, or none"
}

// The server a fresh install uses until the user saves another one. Empty leaves the
// app without a server, as in a development build.
val defaultServer = System.getenv("SHARELY_DEFAULT_SERVER")?.trim().orEmpty()
check(defaultServer.isEmpty() || Regex("https://[A-Za-z0-9.-]+(:[0-9]+)?").matches(defaultServer)) {
    "SHARELY_DEFAULT_SERVER must look like https://host, got '$defaultServer'"
}

android {
    namespace = "dev.sharely.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.sharely.android"
        minSdk = 26
        targetSdk = 35
        versionCode = androidVersionCode
        versionName = androidVersionName
        fcmSettings.forEach { (name, value) -> buildConfigField("String", name, "\"$value\"") }
        buildConfigField("String", "DEFAULT_SERVER", "\"$defaultServer\"")
        // What the shared core is built for (scripts/build-android-native.sh). Libraries
        // bring files for others, where the app would install and not start.
        ndk.abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
    }

    sourceSets["main"].java.srcDir(rootProject.file("../../bindings/kotlin"))

    // People download the whole APK from the website: compressed, it is less than half.
    packaging.jniLibs.useLegacyPackaging = true

    buildFeatures {
        compose = true
        buildConfig = true
    }

    val uploadKeystore = System.getenv("SHARELY_UPLOAD_KEYSTORE")
    val uploadAlias = System.getenv("SHARELY_UPLOAD_KEY_ALIAS")
    val uploadStorePassword = System.getenv("SHARELY_UPLOAD_STORE_PASSWORD")
    val uploadKeyPassword = System.getenv("SHARELY_UPLOAD_KEY_PASSWORD")
    if (listOf(uploadKeystore, uploadAlias, uploadStorePassword, uploadKeyPassword).all { !it.isNullOrBlank() }) {
        signingConfigs {
            create("release") {
                storeFile = file(uploadKeystore!!)
                storePassword = uploadStorePassword
                keyAlias = uploadAlias
                keyPassword = uploadKeyPassword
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
            signingConfig = signingConfigs.findByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }
}

tasks.configureEach {
    if (name == "assembleRelease" || name == "bundleRelease") {
        doFirst {
            check(!System.getenv("SHARELY_ANDROID_VERSION_CODE").isNullOrBlank()) {
                "Release builds require SHARELY_ANDROID_VERSION_CODE to be set to a positive, unused integer"
            }
            val requiredSecrets = listOf(
                "SHARELY_UPLOAD_KEYSTORE",
                "SHARELY_UPLOAD_KEY_ALIAS",
                "SHARELY_UPLOAD_STORE_PASSWORD",
                "SHARELY_UPLOAD_KEY_PASSWORD",
            )
            val missing = requiredSecrets.filter { System.getenv(it).isNullOrBlank() }
            check(missing.isEmpty()) {
                "Release signing requires protected environment variables: ${missing.joinToString()}"
            }
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.work:work-runtime-ktx:2.10.0")
    implementation(platform("androidx.compose:compose-bom:2025.02.00"))
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.1")
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    // The QR scanner: the camera, and reading codes on the phone itself. See Scanner.kt.
    implementation("androidx.camera:camera-camera2:1.4.1")
    implementation("androidx.camera:camera-lifecycle:1.4.1")
    implementation("androidx.camera:camera-view:1.4.1")
    implementation("com.google.zxing:core:3.5.3")
    // Push wake-ups that carry no content; see Push.kt.
    implementation("com.google.firebase:firebase-messaging:24.1.0")
    // Google Play subscriptions; purchases are verified by the server.
    implementation("com.android.billingclient:billing-ktx:7.1.1")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
