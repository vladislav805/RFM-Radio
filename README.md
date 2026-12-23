# Real FM Radio [![Releases](https://img.shields.io/github/downloads/vladislav805/RFM-Radio/total)](https://github.com/vladislav805/RFM-Radio/releases/latest)

<table>
<tr>
<td valign="top">

Real FM hardware radio app for rooted Android devices (Qualcomm Snapdragon and Samsung Exynos S610).

[<img alt="IzzyRepo" src="https://gitlab.com/IzzyOnDroid/repo/-/raw/master/assets/IzzyOnDroid.png" width="176" />](https://apt.izzysoft.de/fdroid/index/apk/com.vlad805.fmradio)

### Requirements

- Android 6.0+ (SDK 23+).
- Root access is required, especially on AOSP-based ROMs.

### Features

- Live FM playback using supported hardware backend.
- RDS metadata: PS, RT, RT+, PTY, PTYN, CT, TP, TA, M/S, ECC, AF.
- Recording to `.wav` (16-bit PCM), `.mp3` (96–320 kbps CBR), and `.opus` (48–160 kbps VBR) in stereo or mono with embedded RDS, signal telemetry, and waveform metadata.
- Built-in recordings browser, player (live RDS/signal replay, waveform scrubbing), lossless trimmer, and MP4 video export.
- Favorites (presets) with multiple custom lists stored in SQLite, plus JSON/ZIP import & export.
- Homescreen widgets (`4×1` and `2×1`) and Material 3 Light/Dark/System themes.
- Optional diagnostic logging (disabled by default): filtered FM/audio `logcat` capture in RAM with live preview and manual ZIP export for bug reports.

</td>
<td width="280" align="center" valign="middle">
<img src="fastlane/metadata/android/en-US/images/phoneScreenshots/1.png" width="260" alt="Main screen"/>
</td>
</tr>
</table>

## Engineering documentation

The [hardware engineering guide](docs/README.md) explains backend selection,
FM reception, audio routing and vendor-specific controls.

## Tested devices

Compatibility depends on the FM hardware, kernel driver, and vendor components in the ROM. Live testing has been performed on:

| Device | SoC / FM tuner | OS | Backend | Tested by |
| --- | --- | --- | --- | --- |
| Xiaomi Redmi 4A | Qualcomm Snapdragon 425 (MSM8937) | Android 10 (Resurrection Remix 8.6.5) | Qualcomm V4L2 | [@vladislav805](https://github.com/vladislav805) |
| Xiaomi Mi A1 | Qualcomm Snapdragon 625 (MSM8953) | Android 7.1.2 (AOSP) | Qualcomm V4L2 | [@vladislav805](https://github.com/vladislav805) |
| Xiaomi Poco X3 Pro | Qualcomm Snapdragon 860 (SM8150-AD) | Android 15 (crDroid 11.12) | Qualcomm FM HCI (`libfm-hci`) | [@vladislav805](https://github.com/vladislav805) |
| Samsung Galaxy A51 | Samsung Exynos 9611 (S610) | Android 11 (OneUI 3.0) | Samsung Exynos S610 | [@vladislav805](https://github.com/vladislav805) |
| Sony Xperia 5 IV (SO-54C) | Qualcomm Snapdragon 8 Gen 1 / Richwave RTC6226 | Android 14 | Richwave RTC6226 (V4L2) | [@TestingAvail](https://github.com/TestingAvail) |

## Favorites UX

- Main screen: tune quickly, reorder presets, switch active favorite list.
- Favorite Lists screen: manage lists (create, rename, remove, import, export).

## Settings highlights

### Tuner

#### Enable RDS

RDS is a radio data system.
When this option **is enabled**, the application will display data transmitted from the radio station, such as the Program Service and Radio Text.

#### Antenna

Select an antenna. In most cases: 0 - default, headphones; 1 - internal (bad quality).

#### Notch filter (EMI suppression)

Controls the Qualcomm hardware RF notch filter (`Auto`, `Low`, `High`) to suppress narrowband interference from the display, CPU, or PMIC clock lines on affected frequencies.

### Application
#### Autostart

If enabled, audio from the radio will be immediately turned on after starting the application.


### Notifications
#### Show PS in title

If the option is enabled, then with the "Enable RDS" option enabled, the Program Service and Radio Text will be displayed in the notification header.

### Diagnostics
#### Collect diagnostic logs

Disabled by default. When enabled manually for troubleshooting or bug reports, the app runs a filtered root `logcat` session while the radio is active (capturing only RFM Radio, `fmbin`, FM HAL, audio warning, and crash tags; all other system logs are silenced via `*:S`) and stores up to 16 MB in a RAM ring buffer with a live 50-line preview. Nothing is written to storage or sent over the network — diagnostic ZIP archives (`metadata.txt` + `fm-log.txt`) are created only when you manually tap **Save** or **Share**.


## Screenshots

<table>
<tr>
<td align="center"><img src="fastlane/metadata/android/en-US/images/phoneScreenshots/2.png" alt="Scanning stations"/></td>
<td align="center"><img src="fastlane/metadata/android/en-US/images/phoneScreenshots/3.png" alt="Recordings player"/></td>
<td align="center"><img src="fastlane/metadata/android/en-US/images/phoneScreenshots/4.png" alt="Recording trimmer"/></td>
<td align="center"><img src="fastlane/metadata/android/en-US/images/phoneScreenshots/5.png" alt="Settings screen"/></td>
</tr>
<tr>
<td align="center"><sub>Scanning stations</sub></td>
<td align="center"><sub>Recordings player</sub></td>
<td align="center"><sub>Recording trimmer</sub></td>
<td align="center"><sub>Settings</sub></td>
</tr>
</table>

## Building

Clone the repository with submodules:

```bash
git clone --recursive https://github.com/vladislav805/RFM-Radio.git
```

For an existing checkout:

```bash
git submodule update --init --recursive
```

```bash
./gradlew :app:assembleDebug
```

`make build-debug` produces one universal ARM debug APK. `make build-release`
produces two standalone APKs with the same application ID, version and version code:

| Android ABI | Release APK |
| --- | --- |
| `arm64-v8a` (64-bit) | `app/build/outputs/apk/arm64/release/*-arm64-v8a.apk` |
| `armeabi-v7a` (32-bit) | `app/build/outputs/apk/armv7/release/*-armeabi-v7a.apk` |

Each release APK includes the MP3 and Opus encoders and FM executable for its ABI.
Use `adb shell getprop ro.product.cpu.abilist` to see the ABIs supported by the
device. `make deploy-release` chooses the APK for the connected device and uses
`jq` to read its filename from Gradle’s output metadata.

Gradle builds the native MP3 and Opus encoders and the Rust FM backend (`fmbin-rs/`) automatically. Building `fmbin` requires a Rust toolchain with the `armv7-linux-androideabi` and `aarch64-linux-android` targets (`rustup target add armv7-linux-androideabi aarch64-linux-android`) plus Android NDK `29.0.14033849`.

The MP3 encoder uses LAME 4.0 from the [enzo1982/lame](https://github.com/enzo1982/lame)
SVN mirror, pinned as a Git submodule to commit
`5a2d347159f9e6e441ee436407949e122ae802dc` (tag `RELEASE__4_0`). The encoder
sources and headers match the official 4.0 release archive. CMake builds the
checked-out sources without downloading dependencies. Ogg Opus recording uses
the libopus 1.6.1 and libopusenc 0.3 submodules. Both are linked into a single
JNI library for each ABI, including support for 44.1 kHz capture on Android 7.

Run Java unit tests with `make test-java` and native host tests with `make test-native`.

## GitHub Actions

Pull requests and pushes to `master` run native host tests, build a debug APK,
and run Android unit tests. APKs and unit test reports are available as workflow
artifacts.

Pushing a `vMAJOR.MINOR.PATCH` tag or manually running **Android Build** with a
version builds both ARM release APKs. The workflow verifies the requested
version and the architecture of both encoders and `fmbin` in each APK, then
attaches both files to the draft GitHub release.

Release signing uses the repository secrets `ANDROID_RELEASE_KEYSTORE_BASE64`,
`ANDROID_RELEASE_STORE_PASSWORD`, `ANDROID_RELEASE_KEY_ALIAS`, and
`ANDROID_RELEASE_KEY_PASSWORD`. Without signing credentials, both release APKs are
unsigned. The keystore is removed after the build.

Dependabot checks GitHub Actions updates monthly.

## Inspired by

> Spirit1 and Spirit2 by Mike Reid.
>
> R.I.P. 2016

## Disclaimer

The project is based on hard-to-piece collected documentation around Tavarua, Iris, I2C, V4L2.

## Contributors

- Vladislav Veluga ([@vladislav805](https://github.com/vladislav805)) — developer
- Mike Reid ([@mikereidis](https://github.com/mikereidis)) — developer of Spirit 1/2
- Konstantin Manaev ([@SoSlowMan](https://github.com/SoSlowMan)) — translator (English)
- Andus ([@AndusDEV](https://github.com/AndusDEV)) — translator (Polish)

## Star History

<a href="https://www.star-history.com/?repos=vladislav805%2Frfm-radio&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=vladislav805/rfm-radio&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=vladislav805/rfm-radio&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=vladislav805/rfm-radio&type=date&legend=top-left" />
 </picture>
</a>
