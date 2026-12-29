# Android Vulkan WorldCheck

Release comparison fixture for MAUI World3DSmoke combined mode on BV8800. Run from Rust repository root with Android SDK, NDK, cargo-ndk, arm64 Rust target and matching Skia binaries available.

```powershell
./dev/android.ps1 -Example worldcheck -Abi arm64-v8a -NoInstall
adb install -r target/android/worldcheck/worldcheck.apk
adb shell am start -W -n net.drawnui.worldcheck/com.google.androidgamesdk.GameActivity
adb logcat | Select-String 'WorldCheck '
```

Set ANDROID_SERIAL when multiple devices are connected. For MAUI build and install src/Maui/Tests/World3DSmoke in .NET checkout. Start with `adb shell am start -W -n net.drawnui.worldsmoke/.MainActivity --ez combined true`. Stop each test package before switching.

Both scenes advance by update count. Check internal sizes before comparing. Compare SurfaceFlinger timestamps for Rust SurfaceView and MAUI activity window after warm-up, excluding pending timestamps. These measure host presentation, including composition. They cannot isolate shader execution or interop overhead. Different presentation pipelines may queue or repeat frames. PSS includes host runtime and shared pages.

With both test packages installed and stopped, start on launcher. Run `python examples/worldcheck/measure.py maui rust rust maui` for 12 s per host after 5 s warm-up each. Uses Android 11 SurfaceFlinger layer format. Stops test package after each pass. Check logs for matching dimensions and completed warm-up separately.

For combined MAUI callback and presentation timing run `python examples/worldcheck/measure.py --pace --seconds 34 maui` with matching World3DSmoke host. Allow 450 updates after shader setup. Frame callbacks cover 360 intervals after 90 updates, while presentation sampling begins 5 seconds after launch. Windows overlap but are not synchronized. GC counters report collections, not pause durations.
