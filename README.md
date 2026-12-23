# DeezPortal

An unofficial Deezer player for the Portal+ (Android 9), written in Rust with Tauri. The interface
is sized for its large screen and works in landscape and portrait.

**[Download the latest APK](https://github.com/ahallais/portal-deezer/releases/latest)**

![Home](images/home.jpg)

| Favorites | Now playing |
| --- | --- |
| ![Favorites](images/favorites.jpg) | ![Now playing with the queue](images/now-playing.jpg) |

> Not affiliated with or endorsed by Deezer. It uses the same undocumented calls as Deezer's web
> player, which can change at any time. It plays what your own subscription gives you, nothing more:
> no downloads, no ad skipping. Use it at your own risk.

## Features

- Home with Flow, your favorites, playlists, albums, artists and the current charts
- Search for artists, tracks, albums and playlists; artist, album and playlist pages
- Player with queue, shuffle, repeat, seeking, play next / add to queue, favorites
- Family plans: choose who is listening in the Account tab; the choice is remembered
- Sound quality: MP3 128, MP3 320 or FLAC, as far as the subscription allows
- The queue and position of the last run come back, paused, at the next start

## Privacy

- **Session key ("arl")**: kept in the app's private storage on the device and sent to Deezer only,
  in the requests the app makes for you. It is excluded from backups. The password is typed on
  Deezer's own sign-in page and never seen by the app.
- **Analytics**: none. No advertising, no tracking, no crash reports, no update check. Listens of
  30 seconds or more are reported to Deezer, as its own player does, so your history and
  recommendations stay right and artists are paid.
- **Sign-in page**: Deezer's page runs in a separate screen whose only job is to obtain the session
  key. The advertising, analytics, experiment and survey services that page loads are blocked, and
  everything the page stored is erased once you are signed in.

## Install

1. On the Portal+, open **Settings > Debug** and turn on **ADB Enabled**.
2. Connect the Portal+ to a computer over USB-C and accept the debugging prompt on its screen.
3. Download `DeezPortal.apk` from the [releases](https://github.com/ahallais/portal-deezer/releases/latest) and install it:

   ```sh
   adb install -r -g DeezPortal.apk
   ```

`-r` updates an installed copy and keeps its session. Never `adb uninstall` or clear the app's data
unless you mean to sign out.

## Sign in

Three ways, all on the first screen:

- **Sign in with Deezer** opens Deezer's sign-in page. Needs a WebView recent enough for that page.
- **Import the .arl file**: put the session key in a text file and push it to the Portal; the app
  signs in with it and deletes the file. No password, no security check, no second sign-in:

  ```sh
  adb push session.arl /sdcard/Download/
  ```

  The file holds the arl on its first line and, optionally, the id of the family profile to use on
  the second.
- **Paste your arl**: the `arl` cookie of a signed-in deezer.com browser session.

Treat an arl like a password: it gives access to the account until it expires or you sign out of
that session.

## Limits

- Playback is tied to the app being on screen; the screen is kept on while music plays.
- No lyrics, podcasts, playlist editing or offline listening.
- Uploaded personal MP3s are not listed.

## Build

Needs Rust with the Android targets, Node, JDK 17, and the Android SDK and NDK. Set their paths in `env.sh`.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
./build.sh        # produces DeezPortal.apk
```

To sign the release, create `src-tauri/gen/android/keystore.properties` (ignored by git):

```properties
storeFile=/absolute/path/to/your.jks
password=...
keyAlias=...
```

An update installs over an existing copy only if it is signed with the same key. The build strips
local paths from the binary and stops if any remain.

## Working on the interface without the Portal

    cargo run -p deez-core --example devserver -- /tmp/deez-dev 1420

then open http://127.0.0.1:1420/ in a desktop browser at 1920×1080 or 1080×1920. Real account, real
audio; listens are not reported from the preview. The state folder holds a session: delete it when done.

    cargo run -p deez-core --example smoke -- /tmp/deez-dev [arl file] [profile name]

checks a session against the real service, read-only, including a decrypted stream and seeking.

## Layout

- `core/` — everything that is not Android-specific, testable on the PC (`cargo test -p deez-core`)
  - `deezer.rs` – session from the arl, family profiles, calls, stream address, listen report
  - `api.rs` – Deezer's answers reduced to what the interface shows
  - `crypt.rs` – per-track key and "stripe" decryption of the audio
  - `media.rs` – loopback server the player reads from: download, decrypt on the fly, seeking
- `src-tauri/` – Tauri commands and the Android project (`gen/android`)
  - `MainActivity.kt` – window, and the few things the page asks of Android
  - `LoginActivity.kt` – Deezer's sign-in page with trackers blocked
- `ui/` – interface

## Credits

The way to talk to Deezer follows what the open-source project
[OpenDeezer](https://github.com/Cycl0o0/OpenDeezer) documents in its Go engine. No code was copied.
