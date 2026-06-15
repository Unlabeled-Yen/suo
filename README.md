# 梭 · Suo

**Zero-friction voice input for any app. Press a hotkey, speak, and your words are typed into whatever you're looking at — no clicking, no copy-paste, no window switching.**

100% native Rust. No web stack, no Electron, no separate server. On-device speech recognition — your audio never leaves your machine.

> *Suo (梭) — the weaver's shuttle. Your voice shuttles into any app.*

---

## Demo

> _(demo.gif — press ⌘⇧Space, speak, watch text appear in the focused app)_

---

## Why this is interesting

Most "voice typing" tools either lock you into one app, ship your audio to a cloud API, or drag a whole Chromium runtime along just to capture a microphone. Suo is the opposite:

- **Speak into _anything_.** A global hotkey + OS-level keystroke injection means the text lands in your editor, terminal, chat box, or browser address bar — whatever has focus.
- **Fully on-device.** [whisper.cpp](https://github.com/ggerganov/whisper.cpp) is embedded directly in the binary via FFI. No network, no API key, no privacy trade-off.
- **One self-contained binary.** 5 MB. No Node, no ffmpeg, no Python. The speech model auto-downloads on first run into the OS cache dir.
- **Pure native, zero WebView.** The whole UI is a single menu-bar dot. Audio capture, VAD, transcription, and injection are all Rust.

## Smart send — speak the way you think

Dictation tools force you to either hold a button or accept a fixed timeout that cuts you off mid-thought. Suo watches for two signals:

- **Trigger phrase** — end your sentence with "送出" (*send*) and it fires immediately, stripping the trigger word.
- **Silence fallback** — or just stop talking; after a configurable pause it sends on its own.

Thinking pauses in the middle don't trigger a premature send — the engine transcribes once per pause to check for the trigger, then keeps listening if you resume. Because cpal captures on a dedicated audio thread, **recording never stops while a transcription runs** — no clipped words.

---

## Architecture

```
                 press Cmd+Shift+Space
                          |
            +-------------------------------+
            |  global-hotkey (OS-level)     |
            +---------------+---------------+
                            |
                            v
   +-------------------------------------------------+
   |  engine: smart-send state machine               |
   |                                                 |
   |   Recorder (cpal) --- audio thread ----+        |
   |     |  16k mono PCM, RMS silence (VAD)  |        |
   |     v                                   |        |
   |   on pause > 1.2s --> Transcriber       |        |
   |     |                  (whisper.cpp FFI) |       |
   |     |                      |             |        |
   |     |              trigger word? --------+        |
   |     |              silence > 4s?                  |
   |     v                                             |
   |   zhconv (simplified -> traditional)              |
   +---------------------+---------------------------+
                         |
                         v
            +-------------------------------+
            |  inject (enigo) -> keystrokes |
            |  into the focused app + Enter |
            +-------------------------------+

   menu-bar dot (tray-icon):  green idle / red recording / yellow transcribing
```

Everything above is Rust, in one process. The menu-bar dot is drawn in code (no asset files); state updates flow from the engine thread to the main event loop over a channel and repaint the tray.

## Tech stack

| Concern | Crate | Notes |
|---|---|---|
| Speech-to-text | [`whisper-rs`](https://crates.io/crates/whisper-rs) | whisper.cpp embedded; Metal on macOS |
| Audio capture | [`cpal`](https://crates.io/crates/cpal) | CoreAudio / WASAPI |
| Keystroke injection | [`enigo`](https://crates.io/crates/enigo) | CGEvent / SendInput |
| Global hotkey | [`global-hotkey`](https://crates.io/crates/global-hotkey) | |
| Menu-bar tray | [`tray-icon`](https://crates.io/crates/tray-icon) + [`tao`](https://crates.io/crates/tao) | event loop |
| Simplified→Traditional | [`zhconv`](https://crates.io/crates/zhconv) | pure Rust, no C++ OpenCC |
| Model download | `ureq` + `sha2` | SHA-256 verified, resumable |

---

## Install (macOS)

```bash
git clone <this-repo> suo && cd suo
./packaging/package-macos.sh     # builds dist/Suo.app
./packaging/install-macos.sh     # installs to /Applications + launch-at-login
```

First launch grants two permissions (the OS prompts you):

1. **Microphone** — to hear you.
2. **Accessibility** — to type for you.

The build is ad-hoc signed (no paid Apple Developer account). If Gatekeeper blocks first launch: **right-click → Open**, or `xattr -dr com.apple.quarantine /Applications/Suo.app`.

## Usage

1. Menu-bar shows a green dot.
2. **⌘⇧Space** anywhere → dot turns red, start speaking.
3. Say **"送出"** to send, or just pause; the text types into the focused app.
4. Press **⌘⇧Space** again mid-recording to force-send.

## Configuration

`~/Library/Application Support/suo/config.json` (auto-created):

```json
{
  "partial_ms": 1200,
  "fallback_ms": 4000,
  "silence_rms": 0.018,
  "triggers": ["送出", "傳送", "..."],
  "auto_enter": true,
  "convert_traditional": true
}
```

## Build from source

```bash
cargo build --release            # needs cmake (whisper.cpp build)
cargo test --release             # engine + conversion unit tests
./target/release/suo --smart     # CLI: try the smart-send engine
./target/release/suo --wav f.wav # CLI: transcribe a 16k mono wav (CI-friendly)
```

---

## Platform support

| Platform | Status |
|---|---|
| **macOS** (Apple Silicon) | ✅ Primary. Metal-accelerated. Menu-bar app + launch-at-login. |
| **Windows** | 🟡 Same codebase, built via CI. Global hotkey + injection are supported by the underlying crates. |
| **Linux** | ❌ Out of scope. (Wayland blocks global hotkeys & input injection by design; X11 would work but isn't targeted.) |

## Roadmap

- [ ] First-run model-download progress UI (currently silent in the bundled app)
- [ ] Settings UI (currently `config.json`)
- [ ] Configurable hotkey
- [ ] Windows installer (`.msi`) polish + signing
- [ ] Notarized macOS build (requires paid Apple Developer account)

## License

MIT — see [LICENSE](LICENSE).
