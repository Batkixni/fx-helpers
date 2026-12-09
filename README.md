# fx-helpers

English | [繁體中文](./README.zh-TW.md)

Out-of-process host workers for **Adobe After Effects (`.aex` / `.plugin`)** and **OpenFX 1.4 (`.ofx`)** image-effect plug-ins, unified behind a single `stdin`/`stdout` JSON-lines protocol (`protocol: 1`).

Native VFX plug-ins are arbitrary C/C++ dynamic libraries with thread-affine state, custom memory allocators, and frequent segfaults or unhandled C++ exceptions across ABI boundaries. `fx-helpers` isolates plug-in execution inside disposable Rust worker processes so any host application — regardless of language or UI runtime — can load, inspect, and render `.aex` and `.ofx` effects without linking the AE/OFX C SDKs or risking host process stability.

---

## Technical Architecture

### 1. Process Isolation & Wire Boundary

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ Host Application (Go / C++ / Rust / Python / UXP / TouchDesigner / ...) │
│  - Owns UI, timeline, media I/O, parameter state, file watching         │
│  - Never calls LoadLibrary / dlopen on third-party .aex / .ofx binaries │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ stdin / stdout (UTF-8 JSON Lines, 1 req → 1 resp)
                                │ stderr (diagnostic / plug-in logs)
                ┌───────────────┴───────────────┐
                ▼                               ▼
┌───────────────────────────────┐ ┌───────────────────────────────────────┐
│ aex-helper.exe                │ │ ofx-helper.exe                        │
│  - aexlo v0.3.0 (AE SDK host) │ │  - fx-ofx (OFX 1.4 CPU host)          │
│  - Instance cache (keyed by   │ │  - fx-plugin-api (standalone v2 ABI)  │
│    path + instance id)        │ │  - Registry + per-instance pool       │
│  - catch_unwind per command   │ │  - Magic-checked FFI + catch_unwind   │
│  - AEGP_PersistentDataSuite3  │ │  - 32-bit float premultiplied RGBA    │
│    disk backing (env path)    │ │    internal render pipeline           │
│  - Optional CUDA GPU path     │ │  - Child process cleanup on shutdown  │
└───────────────────────────────┘ └───────────────────────────────────────┘
```

- **Crash Containment**: Every request runs inside `std::panic::catch_unwind`. If a native plug-in triggers a hardware fault (`SIGSEGV` / `ACCESS_VIOLATION`) or aborts across FFI, only the helper process terminates; the host detects EOF on `stdout`, preserves user state, and respawns a clean worker on the next frame.
- **Zero-Lock Reloading**: Because plug-ins are loaded in a child process, hosts on Windows can shadow-copy `.aex`/`.ofx` binaries to a temp directory and restart the worker without holding a `LoadLibrary` file lock on compiler/linker outputs.
- **Zero-Unsafe Helper Binaries**: Both `aex-helper` and `ofx-helper` enforce `#![forbid(unsafe_code)]`. All C-ABI/FFI `unsafe` code is confined strictly inside `aexlo` and `crates/fx-ofx`.

### 2. Pixel & Color Pipeline

| Stage | `aex-helper` (`.aex`) | `ofx-helper` (`.ofx`) |
| :--- | :--- | :--- |
| Wire Input | Base64 straight 8-bit RGBA (`row-major`, top-down) | Base64 straight 8-bit RGBA (`row-major`, top-down) |
| Internal Buffer | `aexlo::Layer<Depth8>` (or CUDA GPU world when `EFFECTCRAFT_AEX_GPU=1`) | Premultiplied `f32` RGBA (`Vec<[f32; 4]>`, full 32 bpc float) |
| Render Path | `aexlo` automatic dispatch: GPU → SmartRender → Legacy | OFX `BeginSequenceRender` → `Render` → `EndSequenceRender` |
| Wire Output | Straight 8-bit RGBA (Base64) | Unpremultiplied & clamped straight 8-bit RGBA (Base64) |
| Max Frame Size | `4096 × 4096` (64 MiB raw) | `8192 × 8192` (256 MiB raw) |

### 3. Workspace Crate Structure

```text
fx-helpers/
├── crates/
│   ├── fx-plugin-api/   # Standalone v2 effect plug-in traits & manifest schema
│   │                    # (PluginManifest, PluginParam, PluginFrame, PluginHost, EffectPlugin)
│   ├── fx-ofx/          # Standalone OpenFX 1.4 CPU host (FFI, property/param/clip/memory/
│   │                    # multithread suites, bundle discovery, crash blocklist, child cleanup)
│   ├── ofx-helper/      # Out-of-process JSON-lines CLI wrapping fx-ofx
│   └── aex-helper/      # Out-of-process JSON-lines CLI wrapping aexlo v0.3.0
└── .github/workflows/
    └── release.yml      # Tag-triggered Windows x64 release build
```

- **`fx-plugin-api`** decouples `fx-ofx` from any specific host editor engine, exposing only the minimal manifest, flattened parameter buffer, and `PluginHost` / `EffectPlugin` traits.
- **`aex-helper`** implements `aexlo::AppHost` with `is_render_engine() = false`, exposes `PF_Cmd_DO_DIALOG` (`dialog`) and `PF_Cmd_USER_CHANGED_PARAM` (`button`), and forwards `AEXLO_PREFS_PATH` so `AEGP_PersistentDataSuite3` persists plug-in preferences and vendor license records to disk across worker restarts.

---

## Protocol Specification (`protocol: 1`)

Each request is a single newline-delimited JSON object written to `stdin`; each response is a single newline-delimited JSON object read from `stdout`.

### Requests

| `op` | Supported By | Required Fields | Behavior |
| :--- | :--- | :--- | :--- |
| `ping` | Both | — | Returns `{"ok":true,"protocol":1,"name":"aex-helper"\|"ofx-helper"}`. |
| `scan` | `ofx-helper` | — | Scans standard OS OFX directories (`C:\Program Files\Common Files\OFX\Plugins`, etc.) and returns all discovered effect manifests. |
| `load` | Both | `path` | Loads an `.aex` file or `.ofx` bundle/directory and returns `{"ok":true,"effects":[...]}` with normalized parameter descriptors. |
| `render` | Both | `width`, `height`, `pixels`, (`path` or `id`) | Renders one frame at `time` (seconds) and `fps` with `params` overrides. Returns `{"ok":true,"width":W,"height":H,"pixels":"<base64>"}`. |
| `button` | `aex-helper` | `path`, `instance`, `index` | Dispatches `PF_Cmd_USER_CHANGED_PARAM` for a `button` parameter. |
| `dialog` | `aex-helper` | `path`, `instance` | Dispatches `PF_Cmd_DO_DIALOG` (the effect's Options dialog). |
| `quit` | Both | — | Flushes state, terminates plug-in helper child processes (`fx_ofx::shutdown`), and exits cleanly. |

### Normalized Parameter Schema

Both helpers emit a consistent parameter descriptor array inside `effects[].params`:

| `type` | `aex` Tag | Descriptor Fields | Render Payload Fields |
| :--- | :--- | :--- | :--- |
| `slider` | `float` / `fixed` / `int` | `default`, `min`, `max`, `decimals`, `integer` | `value` (`f64`) |
| `angle` | `angle` | `default` | `value` (`f64`, degrees) |
| `checkbox` | `checkbox` | `default` (`bool`) | `value` (`0` or `1`) |
| `popup` | `popup` | `options` (`string[]`), `default` (0-based) | `value` (0-based index) |
| `point` | `point` | `default: [x, y]` (normalized `0..1`) | `x`, `y` (pixel coordinates) |
| `point3` | `point3` | `default: [x, y, z]` | `x`, `y`, `z` |
| `color` | `color` | `default: [r, g, b, a]` (`0..1`) | `r`, `g`, `b`, `a` (`0..1`) |
| `button` | `button` | `index`, `name` (`aex-helper` only) | Triggered via `op: "button"` |
| `text` | `text` | `default` (`ofx-helper` only) | `text` (`string`) |

### Environment Variables

- `AEXLO_PREFS_PATH` (`aex-helper`): File path for persistent `AEGP_PersistentDataSuite3` storage (tab-delimited hex key-value file). When unset, preferences remain in-memory only.
- `EFFECTCRAFT_AEX_GPU=1` (`aex-helper`): Enables `aexlo`'s dynamic CUDA GPU render path (`cudarc`). Disabled by default to avoid driver-level crashes on systems without compatible CUDA runtimes.

---

## Where This Project Can Be Embedded

Because the integration surface is strictly `stdin`/`stdout` JSON lines with no C/FFI bindings required on the host side, `fx-helpers` fits directly into:

1. **Standalone Plug-in Dev Workbenches** (e.g., [`Batkixni/aexlo-gui`](https://github.com/Batkixni/aexlo-gui)): Real-time parameter UI, shadow-copy `.aex` hot-reload, video timeline scrubbing, and offline MP4/PNG export without launching After Effects.
2. **Non-Linear Video Editors & Compositors**: Drop-in out-of-process backend for third-party `.aex` and `.ofx` effects (identical to EffectCraft's out-of-process architecture).
3. **Adobe Photoshop Bridges**:
   - *UXP Panel + Localhost Daemon*: Reads layer pixels via `imaging.getPixels()`, forwards to `aex-helper` / `ofx-helper`, writes back via `imaging.putPixels()`.
   - *Thin `.8bf` Smart Filter Proxy*: Delegates `FilterRecord` pixel buffers to the helpers so Photoshop gains Smart Filter support for AE/OFX plug-ins without risking PS crashes.
4. **TouchDesigner Bridges**:
   - *External Spout + OSC Bridge*: Receives GPU textures via Spout and CHOP modulation via OSC, applying `.aex`/`.ofx` effects out-of-process for crash-safe live visuals.
   - *C++ TOP / Script TOP*: Drives `aex-helper` or `ofx-helper` from a custom TouchDesigner operator.
5. **Headless Automation & CI Pipelines**: Scriptable frame rendering from Python, Go, Node.js, or shell scripts for batch asset generation, visual regression testing, and plug-in compatibility sweeps.

---

## Building & Testing

**Requirements**: Rust `1.99+` (Windows x64 or macOS arm64; LLVM/Clang in `PATH` on Windows for `after-effects-sys` bindgen).

```powershell
cargo build --release --bins
```

Produced binaries:
- `target/release/aex-helper.exe`
- `target/release/ofx-helper.exe`

Smoke test:

```powershell
@('{"op":"ping"}','{"op":"quit"}') | .\target\release\aex-helper.exe
@('{"op":"ping"}','{"op":"quit"}') | .\target\release\ofx-helper.exe
```

---

## License

[MIT](./LICENSE)
