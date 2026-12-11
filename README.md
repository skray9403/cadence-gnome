# Cadence Music for GNOME

A 1:1 native GNOME port of **Cadence Music** (`skray9403/cadence-music`, `exp/m3-expressive-color`) built in **Rust**, **GTK4**, **Libadwaita**, **GStreamer/PipeWire**, and **MPRIS2 D-Bus**.

## 1:1 Feature Parity Map

| Android Cadence (`exp/m3-expressive-color`) | GNOME Native Port (`cadence-gnome`) |
|---|---|
| `MusicModels.kt`, `PreferencesRepository.kt`, `CadenceExtrasStore.kt`, `MediaStoreScanner.kt`, `CadenceDownloadManager.kt` | `cadence-core` (XDG JSON config/data, `lofty` FLAC/WAV/Opus/MP3 scanner, offline download cache, pins, listening recap stats, `CleanStudioGuard`, `PlaylistImporter`) |
| `CadenceDspConfig.kt` + `CadenceDspProcessor.kt` | `cadence-dsp` (64-bit RBJ biquads, 9-band GEQ, Bass/Treble shelves, ISO 226:2003 equal loudness, Clarity & Air micro-dynamics, Sing mid-side vocal reduction, BS2B 700 Hz crossfeed, AutoEQ `.txt` parser, soft-clip limiter, bit-perfect USB bypass) |
| `InnerTube.kt`, `Context.kt` | `cadence-innertube` (`WEB_REMIX` + `SAPISIDHASH` auth, `VISIONOS`/`ANDROID_VR` un-ciphered audio streams, Home, Search, Browse, Radio, Lyrics, Account Info) |
| `AppleMusicMatcher.kt` | `cadence-apple` (title cleaning/canonicalization, iTunes Search scoring with edition penalties, 1200×1200 artwork disk cache, Apple Music playlists) |
| `LyricsEngine.kt` | `cadence-lyrics` (Local `.lrc` auto-matcher, NetEase YRC word-synced, LRCLIB synced search, YouTube fallback, ELRC parser/exporter, user overrides) |
| `NectarLinkManager.kt` | `cadence-nectar` (wire-compatible 4-byte length-prefixed JSON TCP framing for live handoff/commands/release with Android Cadence) |
| Jetpack Compose + Media3 ExoPlayer + MediaSession | `cadence-gnome` (`gtk4 0.11`, `libadwaita 0.9.2`, GStreamer `playbin3` + PipeWire sink + in-place DSP pad probe, `zbus` MPRIS2 D-Bus) |

## Building on Fedora 45 / GNOME 51

```bash
sudo dnf install rust cargo gcc pkg-config gtk4-devel libadwaita-devel gstreamer1-devel gstreamer1-plugins-base-devel openssl-devel
cargo test --workspace --no-default-features
cargo build --workspace --release
./install.sh
```
