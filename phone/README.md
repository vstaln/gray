# Gray for phones

One Kotlin app for Android and iPhone, built with Compose Multiplatform. It is an early version and has not been released.

- `shared/` holds every screen and the connection to Gray.
- `app/` is the Android app.
- `ios/` is the iPhone app. Its Xcode project is made with [XcodeGen](https://github.com/yonaskolb/XcodeGen).

## Build for Android

You need JDK 21 and the Android SDK. Make a debug key once, then build:

```
keytool -genkeypair -keystore debug.keystore -storepass android -keypass android -alias androiddebugkey -keyalg RSA -validity 10000 -dname CN=Debug
./gradlew assembleDebug
```

The app is written to `app/build/outputs/apk/debug/app-debug.apk`.

## Build for iPhone

You need a Mac with Xcode:

```
brew install xcodegen
cd ios && xcodegen
open Gray.xcodeproj
```

To run it on a real iPhone, choose your own team under Signing in Xcode.

## Connect to a computer

Run `gray remote pair` on the computer and scan the code it shows. The phone reaches the computer through Tailscale.
