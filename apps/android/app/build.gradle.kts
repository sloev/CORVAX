// The CORVAX app: Android's own API and our Rust code (../build.sh puts it in jniLibs). No WebView and no libraries.
// The version is set here, by hand, for each release. An installed app only takes a higher versionCode.
plugins { id("com.android.application"); id("org.jetbrains.kotlin.android") }

fun setting(name: String, default: String) = providers.gradleProperty(name).orElse(default).get()
val releases = "https://github.com/sloev/CORVAX/releases/download/"

android {
    namespace = "io.github.sloev.corvax"
    compileSdk = 36
    defaultConfig {
        applicationId = "io.github.sloev.corvax"
        minSdk = 26; targetSdk = 36
        versionCode = setting("corvaxCode", "10").toInt(); versionName = setting("corvaxName", "0.4.5")
        // tests use another place for updates, on the computer that runs the emulator
        val updates = setting("corvaxUpdates", releases)
        buildConfigField("String", "UPDATES", "\"$updates\"")
        manifestPlaceholders["cleartext"] = updates.startsWith("http://").toString()
    }
    buildFeatures { buildConfig = true }
    signingConfigs {
        // without a key the APK is unsigned, and is signed afterwards by whoever has the key
        System.getenv("CORVAX_KEYSTORE")?.let { f -> create("key") { storeFile = file(f); storePassword = System.getenv("CORVAX_KEYSTORE_PASSWORD"); keyAlias = System.getenv("CORVAX_KEY_ALIAS"); keyPassword = storePassword } }
    }
    buildTypes { release {
        isMinifyEnabled = true; isShrinkResources = true
        proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        signingConfig = signingConfigs.findByName("key")
    } }
    // smaller to download; the phone unpacks the Rust code when it installs
    packaging { jniLibs { useLegacyPackaging = true } }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    dependenciesInfo { includeInApk = false }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }
