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

## Where Gray runs

The app opens into a new chat. The place chip above the message box picks where that chat runs.

- **On an Android phone:** Gray itself can run inside the app on arm64 phones. This needs `libgray.so`, `libremote.so`, `libchatgpt.so` and `libopen.so` in `app/src/main/jniLibs/arm64-v8a`. They are not in this repository, so an app built from it only connects to computers. There is no git, Node or Python on the phone.
- **On an iPhone:** iOS does not let an app start other programs, so chats always run on a computer.

## Connect to a computer

Run `gray remote pair` on the computer and scan the code it shows. The phone reaches the computer through Tailscale.
