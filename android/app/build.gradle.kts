import java.util.Properties
import java.util.Base64

plugins {
    id("com.android.application")
    id("dev.flutter.flutter-gradle-plugin")
}

val dartDefines = providers.gradleProperty("dart-defines").orNull.orEmpty()
    .split(",").filter { it.isNotEmpty() }
    .associate {
        val decoded = String(Base64.getDecoder().decode(it), Charsets.UTF_8)
        decoded.substringBefore("=") to decoded.substringAfter("=", "")
    }

val releaseKey = rootProject.file("key.properties")
val releaseProperties = Properties()
if (releaseKey.exists()) {
    releaseKey.inputStream().use { releaseProperties.load(it) }
}

android {
    namespace = "com.duanju.duanju_app"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = "28.2.13676358"

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "com.duanju.duanju_app"
        // minSdk 24（Android 7.0）：工具链硬下限 23，依赖链下限 ffmpeg_kit=24，
        // 24 即可达的最低档。adaptive-icon 三件套迁至 res/mipmap-anydpi-v26/，
        // API 24/25 设备由 scripts/gen_legacy_icons.py 生成的 res/mipmap-*/
        // app_icon.png（mdpi..xxxhdpi 五密度）兜底。改图标时同步重跑该脚本。
        minSdk = 24
        targetSdk = flutter.targetSdkVersion
        versionCode = flutter.versionCode
        // versionName 附带 pubspec 构建号（flutter.versionCode 在此无 split-per-abi
        // 的 ABI 偏移；偏移是 split 输出阶段才加的）。deviceInfo 渠道把它原样返回，
        // 更新提示依赖 "x.y.z+build" 形态做构建号比较。
        versionName = "${flutter.versionName}+${flutter.versionCode}"
        // 只有真果鉴一个变体，名称与 TV 横幅固定。
        manifestPlaceholders["appLabel"] = "真果鉴"
        manifestPlaceholders["appBanner"] = "@drawable/tv_banner"
    }

    signingConfigs {
        if (releaseKey.exists()) {
            create("release") {
                storeFile = file(requireNotNull(releaseProperties.getProperty("storeFile")))
                storePassword = requireNotNull(releaseProperties.getProperty("storePassword"))
                keyAlias = requireNotNull(releaseProperties.getProperty("keyAlias"))
                keyPassword = requireNotNull(releaseProperties.getProperty("keyPassword"))
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
        }
        release {
            // R8 压缩曾致 release 白屏（shared_preferences getAll 报 NoSuchMethodError），
            // 上游查明根因是 FFmpegKit 的 JNI 类被剥离，插件 2.3.2 起已通过自带
            // consumer-rules 修复（本项目锁 2.6.2 已含）。此处再对全部插件包名做
            // keep 兜底（见 proguard-rules.pro），防止同类反射查找被重命名破坏。
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro")
            signingConfig = signingConfigs.getByName(if (releaseKey.exists()) "release" else "debug")
        }
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter { source = "../.." }

tasks.withType<JavaCompile>().configureEach {
    if (name.contains("Release")) {
        doFirst {
            val registrant = file("src/main/java/io/flutter/plugins/GeneratedPluginRegistrant.java")
            if (registrant.exists()) {
                val generated = registrant.readText()
                val integrationPlugin = Regex(
                    """(?s)    try \{\s*flutterEngine\.getPlugins\(\)\.add\(new dev\.flutter\.plugins\.integration_test\.IntegrationTestPlugin\(\)\);\s*\} catch \(Exception e\) \{[^}]*\}\s*"""
                )
                val release = generated.replace(integrationPlugin, "")
                if (release != generated) registrant.writeText(release)
            }
        }
    }
}
