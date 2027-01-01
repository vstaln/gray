plugins {
    alias(libs.plugins.multiplatform)
    alias(libs.plugins.library)
    alias(libs.plugins.resources)
    alias(libs.plugins.compose)
    alias(libs.plugins.serialization)
}

kotlin {
    android {
        namespace = "id.alignment.gray.shared"
        compileSdk { version = release(37) { minorApiLevel = 2 } }
        minSdk = 28
        androidResources { enable = true }
    }
    listOf(iosArm64(), iosSimulatorArm64()).forEach {
        it.binaries.framework {
            baseName = "Shared"
            isStatic = true
        }
    }
    compilerOptions {
        freeCompilerArgs.add("-Xexpect-actual-classes")
        optIn.add("kotlin.uuid.ExperimentalUuidApi")
        optIn.add("kotlin.time.ExperimentalTime")
    }
    sourceSets {
        commonMain.dependencies {
            api(libs.compose.runtime)
            api(libs.compose.ui)
            api(libs.compose.foundation)
            api(libs.compose.material3)
            implementation(libs.compose.resources)
            implementation(libs.lifecycle)
            implementation(libs.json)
            implementation(libs.coroutines)
            implementation(libs.ktor)
            implementation(libs.ktor.sockets)
            implementation(libs.coil)
            implementation(libs.coil.svg)
        }
        androidMain.dependencies {
            implementation(libs.activity)
            implementation(libs.lifecycle.process)
            implementation(libs.lifecycle.service)
            implementation(libs.coroutines.android)
            implementation(libs.ktor.okhttp)
            implementation(libs.coil.gif)
            implementation(libs.camera)
            implementation(libs.camera.lifecycle)
            implementation(libs.camera.view)
            implementation(libs.barcode)
            implementation(libs.messaging)
        }
        iosMain.dependencies {
            implementation(libs.ktor.darwin)
            implementation(libs.compose.back)
        }
    }
}

compose.resources { packageOfResClass = "id.alignment.gray.res" }
