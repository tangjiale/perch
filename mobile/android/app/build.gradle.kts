plugins {
    id("com.android.application")
    id("kotlin-android")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "com.self.workbench.perch_mobile"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = JavaVersion.VERSION_17.toString()
    }

    defaultConfig {
        // TODO: Specify your own unique Application ID (https://developer.android.com/studio/build/application-id.html).
        applicationId = "com.self.workbench.perch_mobile"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        // 用户看到同版本内的序号，Android 覆盖安装仍比较递增的 versionCode。
        val buildIndex = providers.environmentVariable("PERCH_BUILD_INDEX").orElse("1").get()
        require(buildIndex.matches(Regex("[1-9][0-9]*")))
        resValue("string", "perch_build_index", buildIndex)
    }

    signingConfigs {
        if (System.getenv("PERCH_KEYSTORE") != null) {
            create("perch") {
                storeFile = file(System.getenv("PERCH_KEYSTORE"))
                storePassword = System.getenv("PERCH_STORE_PASSWORD")
                keyAlias = System.getenv("PERCH_KEY_ALIAS")
                keyPassword = System.getenv("PERCH_KEY_PASSWORD")
            }
        }
    }
    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("perch")
        }
    }
}

flutter {
    source = "../.."
}
