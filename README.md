# fx-helpers — Standalone Out-of-Process AEX & OFX Helpers

Independent, crash-isolated Rust CLI helpers for loading and rendering **After Effects (`.aex`)** and **OpenFX (`.ofx`)** effect plug-ins over a single unified **stdin/stdout JSON-lines protocol** — ready to be embedded by any host (GUI workbenches like [`aexlo-gui`](https://github.com/Batkixni/aexlo-gui), Photoshop `.8bf`/UXP bridges, TouchDesigner bridges, or video editors).

---

## Binaries Included

| Binary | Plug-in Format | Backend | Notes |
| :--- | :--- | :--- | :--- |
| **`aex-helper.exe`** | After Effects (`.aex` / `.plugin`) | [`aexlo`](https://github.com/Batkixni/aexlo-gui) (`v0.3.0`) | Supports `ping`, `load`, `render`, `button`, `dialog`, `quit`; `AEXLO_PREFS_PATH` persistent AEGP prefs; optional CUDA via `EFFECTCRAFT_AEX_GPU=1`. |
| **`ofx-helper.exe`** | OpenFX 1.4 (`.ofx` bundles) | `fx-ofx` (extracted from `effectcraft-ofx`) | Supports `ping`, `scan` (`Common Files\OFX\Plugins`), `load`, `render`, `quit`; 32-bit float internal premultiplied RGBA pipeline. |

---

## Unified JSON-Lines Protocol (`protocol: 1`)

Send one JSON object per line on `stdin`, receive one JSON object per line on `stdout`:

```json
{"op":"ping"}
{"op":"scan"}
{"op":"load","path":"C:/Path/To/Effect.aex"}
{"op":"render","path":"C:/Path/To/Effect.aex","id":"","instance":1,"width":640,"height":360,"time":0.0,"fps":30.0,"params":[{"index":1,"aex":"float","value":5.0}],"pixels":"<base64 RGBA8>"}
{"op":"button","path":"C:/Path/To/Effect.aex","instance":1,"index":23}
{"op":"dialog","path":"C:/Path/To/Effect.aex","instance":1}
{"op":"quit"}
```

- `scan` (`ofx-helper`): scans standard system OFX plug-in directories and returns all discovered effects.
- `button` / `dialog` (`aex-helper`): triggers `PF_Cmd_USER_CHANGED_PARAM` / `PF_Cmd_DO_DIALOG` for plug-in buttons and Options/License dialogs.
- `render`: accepts `pixels` as standard Base64 of row-major straight 8-bit RGBA (`width * height * 4` bytes) and returns `{"ok":true,"width":W,"height":H,"pixels":"<base64 RGBA8>"}`.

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

Dual-licensed under **MIT OR Apache-2.0**.
