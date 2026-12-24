buildscript {
    dependencies { classpath(libs.kotlin.gradle) }
}
plugins {
    alias(libs.plugins.android) apply false
    alias(libs.plugins.library) apply false
    alias(libs.plugins.multiplatform) apply false
    alias(libs.plugins.resources) apply false
    alias(libs.plugins.compose) apply false
    alias(libs.plugins.serialization) apply false
}
