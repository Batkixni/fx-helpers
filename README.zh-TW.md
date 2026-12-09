# fx-helpers

[English](./README.md) | 繁體中文

面向 **Adobe After Effects（`.aex` / `.plugin`）** 與 **OpenFX 1.4（`.ofx`）** 影像特效外掛的獨立子進程宿主工具，統一透過同一套 `stdin`/`stdout` JSON-lines 協定（`protocol: 1`）對外提供服務。

原生影視特效外掛本質上是無沙盒的 C/C++ 動態函式庫，具有執行緒親和性狀態、自訂記憶體配置器，且跨 ABI 邊界時常出現段錯誤或未捕獲的 C++ 例外。`fx-helpers` 將外掛執行完全隔離在拋棄式 Rust 子進程中，讓任何語言或 UI 框架編寫的主程式都能載入、查詢參數並渲染 `.aex` 與 `.ofx` 特效，不需自行連結 AE/OFX C SDK，也不會因外掛崩潰而拖垮主程式。

---

## 技術架構

### 1. 進程隔離與通訊邊界

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ 宿主應用（Go / C++ / Rust / Python / UXP / TouchDesigner / ...）         │
│  - 負責 UI、時間軸、影音解碼、參數狀態管理、檔案監聽                      │
│  - 主進程永不對第三方 .aex / .ofx 執行 LoadLibrary / dlopen              │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ stdin / stdout（UTF-8 JSON Lines，一問一答）
                                │ stderr（診斷與外掛日誌）
                ┌───────────────┴───────────────┐
                ▼                               ▼
┌───────────────────────────────┐ ┌───────────────────────────────────────┐
│ aex-helper.exe                │ │ ofx-helper.exe                        │
│  - aexlo v0.3.0（AE SDK Host）│ │  - fx-ofx（OFX 1.4 CPU Host）         │
│  - 實例快取（path + instance）│ │  - fx-plugin-api（獨立 v2 API）       │
│  - 每筆指令皆包 catch_unwind  │ │  - 全域註冊表 + 實例物件池            │
│  - AEGP_PersistentDataSuite3  │ │  - Magic 校驗 FFI + catch_unwind      │
│    磁碟持久化（環境變數指定） │ │  - 內部 32-bit float premultiplied    │
│  - 可選 CUDA GPU 渲染路徑     │ │    RGBA 渲染管線                      │
│                               │ │  - 結束時自動清理外掛殘留子程序       │
└───────────────────────────────┘ └───────────────────────────────────────┘
```

* **崩潰隔離**：所有指令皆在 `std::panic::catch_unwind` 保護下執行；若原生外掛發生硬體異常（`SIGSEGV` / `ACCESS_VIOLATION`）或 FFI abort，僅該 helper 子進程終止。主程式偵測 `stdout` EOF 後可保留使用者狀態，並在下一幀重新拉起乾淨的子進程。
* **無鎖檔熱重載**：由於外掛在獨立子進程載入，Windows 宿主端可先將 `.aex` / `.ofx` Shadow Copy 至暫存目錄再重啟子進程，避免 `LoadLibrary` 鎖死編譯器／連結器輸出檔。
* **邊界安全**：`aex-helper` 與 `ofx-helper` 兩個執行檔皆啟用 `#![forbid(unsafe_code)]`，所有 C-ABI / FFI `unsafe` 程式碼嚴格收斂於 `aexlo` 與 `crates/fx-ofx` 內部。

### 2. 像素與色彩管線

| 階段 | `aex-helper`（`.aex`） | `ofx-helper`（`.ofx`） |
| :--- | :--- | :--- |
| 協定輸入 | Base64 straight 8-bit RGBA（row-major，由上而下） | Base64 straight 8-bit RGBA（row-major，由上而下） |
| 內部緩衝 | `aexlo::Layer<Depth8>`（開啟 `EFFECTCRAFT_AEX_GPU=1` 時走 CUDA GPU World） | Premultiplied `f32` RGBA（`Vec<[f32; 4]>`，完整 32-bit 浮點） |
| 渲染派發 | `aexlo` 自動選擇：GPU → SmartRender → Legacy | OFX `BeginSequenceRender` → `Render` → `EndSequenceRender` |
| 協定輸出 | Straight 8-bit RGBA（Base64） | 反預乘並裁切回 Straight 8-bit RGBA（Base64） |
| 單邊上限 | `4096 × 4096`（64 MiB raw） | `8192 × 8192`（256 MiB raw） |

### 3. Workspace Crate 結構

```text
fx-helpers/
├── crates/
│   ├── fx-plugin-api/   # 獨立 v2 特效外掛介面與 Manifest 結構
│   │                    # （PluginManifest, PluginParam, PluginFrame, PluginHost, EffectPlugin）
│   ├── fx-ofx/          # 獨立 OpenFX 1.4 CPU Host（FFI、Property/Param/Clip/Memory/
│   │                    # MultiThread Suites、Bundle 掃描、崩潰黑名單、子程序清理）
│   ├── ofx-helper/      # 封裝 fx-ofx 的獨立 JSON-lines 子進程 CLI
│   └── aex-helper/      # 封裝 aexlo v0.3.0 的獨立 JSON-lines 子進程 CLI
└── .github/workflows/
    └── release.yml      # 推 v* tag 自動編譯 Windows x64 並發佈 Release
```

* **`fx-plugin-api`** 將 `fx-ofx` 從特定剪輯軟體引擎完全解耦，僅保留最小化的 Manifest、扁平化參數緩衝與 `PluginHost` / `EffectPlugin` trait。
* **`aex-helper`** 實作 `aexlo::AppHost`（`is_render_engine() = false`），開放 `PF_Cmd_DO_DIALOG`（`dialog`）與 `PF_Cmd_USER_CHANGED_PARAM`（`button`），並透過 `AEXLO_PREFS_PATH` 讓 `AEGP_PersistentDataSuite3` 寫入的偏好設定與合法授權資料能跨子進程重啟持久化保留。

---

## 統一協定規格（`protocol: 1`）

`stdin` 每行輸入一筆 JSON 請求，`stdout` 每行回傳一筆 JSON 回應。

### 指令一覽

| `op` | 支援對象 | 必要欄位 | 行為 |
| :--- | :--- | :--- | :--- |
| `ping` | 兩者皆支援 | — | 回傳 `{"ok":true,"protocol":1,"name":"aex-helper"\|"ofx-helper"}`。 |
| `scan` | `ofx-helper` | — | 掃描系統標準 OFX 目錄（如 `C:\Program Files\Common Files\OFX\Plugins`）並回傳所有偵測到的效果清單。 |
| `load` | 兩者皆支援 | `path` | 載入 `.aex` 檔或 `.ofx` bundle／目錄，回傳 `{"ok":true,"effects":[...]}` 及標準化參數定義。 |
| `render` | 兩者皆支援 | `width`, `height`, `pixels`（以及 `path` 或 `id`） | 以指定 `time`（秒）、`fps` 與 `params` 渲染單幀，回傳 `{"ok":true,"width":W,"height":H,"pixels":"<base64>"}`。 |
| `button` | `aex-helper` | `path`, `instance`, `index` | 針對 `button` 參數觸發 `PF_Cmd_USER_CHANGED_PARAM`。 |
| `dialog` | `aex-helper` | `path`, `instance` | 觸發 `PF_Cmd_DO_DIALOG`（外掛 Options / 授權對話框）。 |
| `quit` | 兩者皆支援 | — | 釋放資源、結束外掛衍生子程序（`fx_ofx::shutdown`）並正常退出。 |

### 標準化參數結構（`effects[].params`）

| `type` | `aex` 標記 | 描述欄位 | `render` 傳入欄位 |
| :--- | :--- | :--- | :--- |
| `slider` | `float` / `fixed` / `int` | `default`, `min`, `max`, `decimals`, `integer` | `value`（`f64`） |
| `angle` | `angle` | `default` | `value`（`f64`，角度） |
| `checkbox` | `checkbox` | `default`（`bool`） | `value`（`0` 或 `1`） |
| `popup` | `popup` | `options`（`string[]`）, `default`（0-based） | `value`（0-based 索引） |
| `point` | `point` | `default: [x, y]`（正規化 `0..1`） | `x`, `y`（像素座標） |
| `point3` | `point3` | `default: [x, y, z]` | `x`, `y`, `z` |
| `color` | `color` | `default: [r, g, b, a]`（`0..1`） | `r`, `g`, `b`, `a`（`0..1`） |
| `button` | `button` | `index`, `name`（僅 `aex-helper`） | 以 `op: "button"` 觸發 |
| `text` | `text` | `default`（僅 `ofx-helper`） | `text`（`string`） |

### 環境變數

* `AEXLO_PREFS_PATH`（`aex-helper`）：指定 `AEGP_PersistentDataSuite3` 的磁碟持久化路徑（Tab 分隔 Hex 鍵值檔）；未設定時僅存於記憶體。
* `EFFECTCRAFT_AEX_GPU=1`（`aex-helper`）：啟用 `aexlo` 動態載入的 CUDA GPU 渲染路徑（`cudarc`）；預設關閉以避免無對應驅動環境下發生異常。

---

## 適用整合場景

由於對外介面僅依賴標準輸入輸出與 JSON Lines（宿主端零 C/FFI 綁定成本），本專案可直接作為底層後端嵌入以下系統：

1. **獨立外掛開發工作台**（如 [`Batkixni/aexlo-gui`](https://github.com/Batkixni/aexlo-gui)）：提供即時參數調整、Shadow Copy 熱重載、影片時間軸預覽與離線 PNG/MP4 輸出，開發外掛時無須反覆重開 After Effects。
2. **非線性剪輯與合成軟體**：直接作為第三方 `.aex` 與 `.ofx` 特效的子進程執行後端（與 EffectCraft 採相同隔離模型）。
3. **Adobe Photoshop 橋接外掛**：
   * *UXP 面板 + 本機服務*：透過 `imaging.getPixels()` / `putPixels()` 與 helper 交換圖層像素。
   * *極薄 `.8bf` 智慧型濾鏡代理*：將 `FilterRecord` 像素交由 helper 渲染，在 PS 內獲得非破壞性智慧型濾鏡能力同時避免外掛造成 PS 閃退。
4. **TouchDesigner 橋接**：
   * *外部 Spout + OSC 橋接*：透過 Spout 收發 GPU 紋理、OSC 接收 CHOP 訊號即時驅動外掛參數，適合現場演出隔離風險。
   * *C++ TOP / Script TOP*：自訂節點內部呼叫 helper 處理幀資料。
5. **無介面批次算圖與 CI 管線**：由 Python、Go、Node.js 或 Shell 腳本直接驅動批次影像處理、視覺回歸測試與外掛相容性自動化掃描。

---

## 編譯與驗證

**環境需求**：Rust `1.99+`（Windows x64 或 macOS arm64；Windows 需於 `PATH` 安裝 LLVM/Clang 供 `after-effects-sys` 執行 bindgen）。

```powershell
cargo build --release --bins
```

編譯產出：
* `target/release/aex-helper.exe`
* `target/release/ofx-helper.exe`

快速驗證：

```powershell
@('{"op":"ping"}','{"op":"quit"}') | .\target\release\aex-helper.exe
@('{"op":"ping"}','{"op":"quit"}') | .\target\release\ofx-helper.exe
```

---

## 授權條款

採用 [MIT License](./LICENSE)。
