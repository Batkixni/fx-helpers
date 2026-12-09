# fx-helpers — Standalone Out-of-Process AEX & OFX Helpers

> **Run After Effects (`.aex`) and OpenFX (`.ofx`) plug-ins from any language, any app, and any pipeline — without opening After Effects, DaVinci Resolve, or Nuke.**

`fx-helpers` packages two crash-isolated Rust CLI workers (`aex-helper` & `ofx-helper`) behind **one unified `stdin/stdout` JSON-lines protocol**. Any host written in Go, Python, Node.js, C++, Rust, or Electron can spawn them, inspect plug-in parameters, and render RGBA frames immediately — with zero FFI glue and full crash protection.

---

## What You Can Build With This (可玩性與應用場景)

Because both **After Effects (`.aex`)** and **OpenFX (`.ofx`)** speak the exact same `load` / `render` contract here, you can drop professional VFX plug-ins (Deep Glow, OLM, Pixel Sorter, Sapphire, Continuum, FilmConvert, open-source OFX, or your own custom plug-ins) into workflows that normally can't touch them:

### 1. Live `.aex` / `.ofx` Dev Workbench & Hot-Reload Previewer
- Pair with [**`Batkixni/aexlo-gui`**](https://github.com/Batkixni/aexlo-gui) (or your own UI) to shadow-copy and hot-reload `.aex` files on every compile without locking the Windows linker (`LNK1104`) and without restarting After Effects.
- Tune parameters live on images or arbitrary-length videos (`ffmpeg`), export full-res PNG/MP4, and keep your host alive even when a plug-in under development segfaults.

### 2. Bring AE & OFX Effects Into Photoshop (平面設計神器)
- Many graphic/poster/esports designers bounce layers from Photoshop to After Effects just for Deep Glow, OLM, or Pixel Sorter.
- **UXP Panel + Localhost Bridge**: Grab layer pixels via PS `imaging.getPixels()`, pipe to `aex-helper` / `ofx-helper`, and write back via `putPixels()`.
- **Native `.8bf` Smart Filter Bridge**: Write a thin C++ `.8bf` filter that delegates rendering to `aex-helper` / `ofx-helper` — giving Photoshop **non-destructive Smart Filters** powered by AE + OFX ecosystems while isolating plug-in crashes outside PS.

### 3. Real-Time Visuals & VJing in TouchDesigner
- Drive `.aex` and `.ofx` parameters at 30–60fps using TouchDesigner's **Audio Reactive, MIDI, OSC, Kinect, or MediaPipe CHOPs**.
- Connect via **Spout + OSC** (crash-proof for live shows) or a thin **TD C++ TOP** / **Script TOP** calling the helpers.

### 4. Headless Batch Rendering, CI & Creative Coding Pipelines
- Automate batch poster/video stylization from **Python, Go, Node.js, or PowerShell** — no GUI, no AE installation required on the machine.
- Build automated visual regression tests or render farms for your own `.aex` / `.ofx` plug-ins.

### 5. Custom Video Editors & Node Compositors
- Drop both `aex-helper.exe` and `ofx-helper.exe` next to your editor binary (as done in EffectCraft) to instantly gain third-party AE + OFX plug-in compatibility without linking unsafe C/C++ plug-ins into your main process.

---

## Included Binaries

| Binary | Format | Engine | Highlights |
| :--- | :--- | :--- | :--- |
| **`aex-helper.exe`** | After Effects (`.aex` / `.plugin`) | [`aexlo v0.3.0`](https://github.com/Batkixni/aexlo-gui) | `ping`, `load`, `render`, `button` (`PF_Cmd_USER_CHANGED_PARAM`), `dialog` (`PF_Cmd_DO_DIALOG`), persistent AEGP prefs (`AEXLO_PREFS_PATH`), optional CUDA (`EFFECTCRAFT_AEX_GPU=1`). |
| **`ofx-helper.exe`** | OpenFX 1.4 (`.ofx` bundles) | `fx-ofx` (extracted from `effectcraft-ofx`) | `ping`, `scan` (`Common Files\OFX\Plugins`), `load`, `render`, `quit`; internal 32-bit float premultiplied RGBA pipeline; automatic child helper cleanup on exit. |

---

## Unified JSON-Lines Protocol (`protocol: 1`)

Send **one JSON object per line** on `stdin`, read **one JSON object per line** on `stdout`.

### Commands

```json
{"op":"ping"}
{"op":"scan"}
{"op":"load","path":"C:/Path/To/Effect.aex"}
{"op":"render","path":"C:/Path/To/Effect.aex","id":"","instance":1,"width":640,"height":360,"time":0.0,"fps":30.0,"params":[{"index":1,"aex":"float","value":5.0}],"pixels":"<base64 RGBA8>"}
{"op":"button","path":"C:/Path/To/Effect.aex","instance":1,"index":23}
{"op":"dialog","path":"C:/Path/To/Effect.aex","instance":1}
{"op":"quit"}
```

### Parameter Kinds Returned by `load` / `scan`

| `type` / `aex` | Fields | Notes |
| :--- | :--- | :--- |
| `slider` (`float` / `fixed` / `int`) | `default`, `min`, `max`, `decimals`, `integer` | Pass `value` in `render` |
| `angle` | `default` | Degrees; pass `value` |
| `checkbox` | `default` | Pass `value` (`0` or `1`) |
| `popup` | `options`, `default` | 0-based index; pass `value` |
| `point` | `default: [x, y]` (normalized `0..1`) | Pass pixel `x`, `y` in `render` |
| `point3` | `default: [x, y, z]` | Pass `x`, `y`, `z` |
| `color` | `default: [r, g, b, a]` (`0..1`) | Pass `r`, `g`, `b`, `a` |
| `button` (`aex-helper`) | `index`, `name` | Trigger via `{"op":"button", ...}` |
| `text` (`ofx-helper`) | `default` | Pass `text` |

### Environment Variables

- `AEXLO_PREFS_PATH` (`aex-helper`): Path to persist `AEGP_PersistentDataSuite3` entries across runs (e.g. `%APPDATA%\aexlo-gui\aegp_prefs.tsv`), allowing legitimately licensed plug-ins that store preferences in AEGP prefs to retain state across restarts.
- `EFFECTCRAFT_AEX_GPU=1` (`aex-helper`): Enable `aexlo`'s CUDA GPU render path when supported by the plug-in and driver.

---

## Quick Test (PowerShell)

```powershell
# Verify both helpers respond to the unified protocol
@('{"op":"ping"}','{"op":"quit"}') | .\aex-helper.exe
@('{"op":"ping"}','{"op":"quit"}') | .\ofx-helper.exe

# Scan all installed OpenFX plug-ins on your machine
@('{"op":"scan"}','{"op":"quit"}') | .\ofx-helper.exe

# Inspect parameters of an After Effects .aex plug-in
@('{"op":"load","path":"C:/AEX/Deep Glow.aex"}','{"op":"quit"}') | .\aex-helper.exe
```

---

## Build from Source

**Prerequisites**: Rust `1.99+` (Windows x64 or macOS arm64; LLVM/Clang in `PATH` for `bindgen` on Windows).

```powershell
cargo build --release --bins
```

Outputs:
- `target/release/aex-helper.exe`
- `target/release/ofx-helper.exe`

---

## Workspace Crates

- `crates/fx-plugin-api` — Minimal standalone effect plug-in API (`PluginManifest`, `PluginFrame`, `EffectPlugin`, `PluginHost`).
- `crates/fx-ofx` — Standalone OpenFX 1.4 CPU host extracted from `effectcraft-ofx`.
- `crates/ofx-helper` — Out-of-process JSON-lines CLI for `.ofx` bundles.
- `crates/aex-helper` — Out-of-process JSON-lines CLI for `.aex` plug-ins.

## License

Licensed under the [MIT License](./LICENSE).
