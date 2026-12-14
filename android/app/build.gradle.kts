plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "io.github.pioterbee.prometh"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.pioterbee.prometh"
        minSdk = 26
        targetSdk = 35
        // Kod wersji z historii gita (scripts/build-apk.sh) — ten sam commit daje
        // ten sam kod (powtarzalna kompilacja, TS-9), kolejne commity — wyższy.
        versionCode = (System.getenv("PROMETH_VERSION_CODE") ?: "1").toInt()
        versionName = "1.1.0"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        // Wspólny klucz testowy z repozytorium: kolejne wersje z CI instalują się
        // jako aktualizacja, bez odinstalowywania (i bez utraty danych).
        // To NIE jest klucz do publikacji w sklepie.
        getByName("debug") {
            storeFile = file("debug.keystore")
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
        // Klucz wydań: tylko z GitHub Secrets (workflow „Wydanie”) albo ze
        // zmiennych środowiska na komputerze właściciela. Nigdy w repozytorium.
        val releaseStore = System.getenv("PROMETH_KEYSTORE")
        if (releaseStore != null) {
            create("release") {
                storeFile = file(releaseStore)
                storePassword = System.getenv("PROMETH_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("PROMETH_KEY_ALIAS")
                keyPassword = System.getenv("PROMETH_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        getByName("release") {
            // Bez zaciemniania kodu: wydanie ma być sprawdzalne i powtarzalne (TS-9).
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("release")
        }
    }

    // Osobny APK dla każdej architektury — telefon pobiera tylko swój.
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a", "x86_64")
            isUniversalApk = false
        }
    }

    packaging {
        jniLibs {
            // Biblioteki natywne skompresowane w APK (mniejszy plik do pobrania).
            useLegacyPackaging = true
            // Biblioteka jest już przycięta przy kompilacji Rusta. Gradle nie
            // przycina jej drugi raz narzędziem z „jakiegoś” NDK — to byłoby
            // źródłem różnic między komputerami (TS-9).
            keepDebugSymbols += "**/*.so"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
    }

    sourceSets {
        getByName("main") {
            // Powiązania UniFFI generowane przez scripts/build-android-core.sh
            java.srcDir("src/generated/kotlin")
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-core")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("androidx.fragment:fragment-ktx:1.8.5")
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.exifinterface:exifinterface:1.3.7")
    // Tryb oszczędzania baterii: okresowe połączenie co 15 min (US-4.4)
    implementation("androidx.work:work-runtime-ktx:2.10.0")

    // Most Kotlin ↔ Rust (UniFFI używa JNA)
    implementation("net.java.dev.jna:jna:5.15.0@aar")

    // Kody QR: generowanie i skanowanie
    implementation("com.google.zxing:core:3.5.3")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")

    // Testy JVM (bez urządzenia)
    testImplementation("junit:junit:4.13.2")

    // Testy na urządzeniu / emulatorze
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test:core-ktx:1.6.1")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
