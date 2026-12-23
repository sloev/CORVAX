// A test app for CORVAX #29. No WebView and no libraries: Android's own API, and our Rust code (../build.sh puts it in jniLibs).
plugins { id("com.android.application"); id("org.jetbrains.kotlin.android") }

android {
    namespace = "dev.corvax.test"
    compileSdk = 36
    defaultConfig { applicationId = "dev.corvax.test"; minSdk = 26; targetSdk = 36; versionCode = 1; versionName = "0.1.0" }
    // a debug build on purpose: it is signed with a throwaway key and is never released
    buildTypes { debug { isMinifyEnabled = false } }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }
