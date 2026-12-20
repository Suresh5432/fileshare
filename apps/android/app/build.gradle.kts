plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "dev.sharely.android"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.sharely.android"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    sourceSets["main"].java.srcDir(rootProject.file("../../bindings/kotlin"))

    buildFeatures {
        compose = true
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
    // The system QR scanner from Google Play services: no camera permission.
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    // Google Play subscriptions; purchases are verified by the server.
    implementation("com.android.billingclient:billing-ktx:7.1.1")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
