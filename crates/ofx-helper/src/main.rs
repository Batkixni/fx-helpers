//! `ofx-helper`: load OpenFX (`.ofx`) plug-in bundles with `fx-ofx` and render frames
//! over the unified stdin/stdout JSON-lines protocol (compatible with `aex-helper`).

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use base64::Engine;
use fx_plugin_api::plugin::{
    PluginFrame, PluginHost, PluginImage, PluginManifest, PluginParamKind, PluginParams,
};
use serde::Deserialize;
use serde_json::{Value, json};

const PROTOCOL: u32 = 1;
const MAX_EDGE: u32 = 8192;
const MAX_BYTES: usize = 8192 * 8192 * 4;

#[derive(Deserialize)]
struct Request {
    op: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    instance: u64,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    time: f64,
    #[serde(default = "default_fps")]
    fps: f64,
    #[serde(default)]
    params: Vec<ParamSet>,
    #[serde(default)]
    pixels: String,
}

fn default_fps() -> f64 {
    30.0
}

#[derive(Deserialize)]
struct ParamSet {
    #[serde(default)]
    id: String,
    #[serde(default)]
    index: usize,
    #[serde(default)]
    value: f64,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    z: f64,
    #[serde(default)]
    r: f64,
    #[serde(default)]
    g: f64,
    #[serde(default)]
    b: f64,
    #[serde(default = "one")]
    a: f64,
    #[serde(default)]
    text: String,
}

fn one() -> f64 {
    1.0
}

struct SimpleHost {
    input: PluginImage,
    flat: Vec<f64>,
    texts: Vec<String>,
    fps: f64,
    time: f64,
    instance_key: u64,
}

impl PluginHost for SimpleHost {
    fn input_at(&self, _layer_time: f64) -> Option<PluginImage> {
        Some(self.input.clone())
    }
    fn layer_input(&self, _param_id: &str, _layer_time: f64) -> Option<PluginImage> {
        None
    }
    fn params_at(&self, _layer_time: f64) -> Option<(Vec<f64>, Vec<String>)> {
        Some((self.flat.clone(), self.texts.clone()))
    }
    fn frame_rate(&self) -> f64 {
        self.fps
    }
    fn time(&self) -> f64 {
        self.time
    }
    fn instance_key(&self) -> u64 {
        self.instance_key
    }
}

fn main() {
    let res = serve();
    fx_ofx::shutdown();
    if let Err(e) = res {
        eprintln!("ofx-helper: {e}");
        std::process::exit(1);
    }
}

fn serve() -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut incoming = stdin.lock().lines();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut quit = false;

    while let Some(line) = incoming.next() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = catch_unwind(AssertUnwindSafe(|| handle(&line, &mut quit)))
            .unwrap_or_else(|_| err("the OFX plug-in panicked"));
        writeln!(out, "{reply}").map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
        if quit {
            break;
        }
    }
    Ok(())
}

fn err(message: &str) -> String {
    json!({"ok": false, "error": message}).to_string()
}

fn handle(line: &str, quit: &mut bool) -> String {
    let req: Request = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => return err(&format!("the request is not JSON: {e}")),
    };
    match req.op.as_str() {
        "ping" => json!({"ok": true, "protocol": PROTOCOL, "name": "ofx-helper"}).to_string(),
        "quit" => {
            *quit = true;
            json!({"ok": true}).to_string()
        }
        "scan" => {
            let mut effects = Vec::new();
            let mut errors = Vec::new();
            for dir in fx_ofx::default_search_paths() {
                if dir.exists() {
                    let report = fx_ofx::load_path(&dir);
                    for loaded in report.loaded {
                        if let Some(p) = fx_plugin_api::plugin::plugin(&loaded.id) {
                            effects.push(describe_manifest(p.manifest(), &loaded.bundle));
                        }
                    }
                    errors.extend(report.errors);
                }
            }
            json!({"ok": true, "effects": effects, "errors": errors}).to_string()
        }
        "load" => {
            if req.path.is_empty() {
                return err("missing OFX plug-in path");
            }
            let report = fx_ofx::load_path(&PathBuf::from(&req.path));
            let mut effects = Vec::new();
            for loaded in report.loaded {
                if let Some(p) = fx_plugin_api::plugin::plugin(&loaded.id) {
                    effects.push(describe_manifest(p.manifest(), &loaded.bundle));
                }
            }
            if effects.is_empty() && !report.errors.is_empty() {
                return err(&report.errors.join("; "));
            }
            json!({"ok": true, "effects": effects, "errors": report.errors}).to_string()
        }
        "render" => match render(&req) {
            Ok(pixels) => json!({"ok": true, "width": req.width, "height": req.height, "pixels": pixels}).to_string(),
            Err(e) => err(&e),
        },
        _ => err("unknown request"),
    }
}

fn describe_manifest(m: &PluginManifest, bundle: &str) -> Value {
    let mut params = Vec::new();
    for (idx, p) in m.params.iter().enumerate() {
        let mut obj = serde_json::Map::new();
        obj.insert("index".into(), json!(idx + 1));
        obj.insert("id".into(), json!(p.id));
        obj.insert("name".into(), json!(p.name));
        obj.insert("group".into(), json!(p.group));
        match &p.kind {
            PluginParamKind::Slider { default, min, max, slider_min, slider_max, decimals, integer } => {
                obj.insert("type".into(), json!("slider"));
                obj.insert("aex".into(), json!(if *integer { "int" } else { "float" }));
                obj.insert("default".into(), json!(default));
                obj.insert("min".into(), json!(slider_min.unwrap_or(*min)));
                obj.insert("max".into(), json!(slider_max.unwrap_or(*max)));
                obj.insert("decimals".into(), json!(decimals));
                obj.insert("integer".into(), json!(integer));
            }
            PluginParamKind::Angle { default } => {
                obj.insert("type".into(), json!("angle"));
                obj.insert("aex".into(), json!("angle"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Checkbox { default } => {
                obj.insert("type".into(), json!("checkbox"));
                obj.insert("aex".into(), json!("checkbox"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Popup { options, default } => {
                obj.insert("type".into(), json!("popup"));
                obj.insert("aex".into(), json!("popup"));
                obj.insert("options".into(), json!(options));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Point { default } => {
                obj.insert("type".into(), json!("point"));
                obj.insert("aex".into(), json!("point"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Color { default } => {
                obj.insert("type".into(), json!("color"));
                obj.insert("aex".into(), json!("color"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Point3 { default } => {
                obj.insert("type".into(), json!("point3"));
                obj.insert("aex".into(), json!("point3"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Text { default } => {
                obj.insert("type".into(), json!("text"));
                obj.insert("aex".into(), json!("text"));
                obj.insert("default".into(), json!(default));
            }
            PluginParamKind::Layer | PluginParamKind::Hidden { .. } => continue,
        }
        params.push(Value::Object(obj));
    }
    json!({
        "id": m.id,
        "name": m.name,
        "category": m.category,
        "version": m.version,
        "path": bundle,
        "has_dialog": false,
        "params": params,
    })
}

fn render(req: &Request) -> Result<String, String> {
    if req.width == 0 || req.height == 0 || req.width > MAX_EDGE || req.height > MAX_EDGE {
        return Err(format!("frames must be between 1 and {MAX_EDGE} pixels on each side"));
    }
    let byte_len = (req.width as usize)
        .checked_mul(req.height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "frame is too large".to_string())?;
    if byte_len > MAX_BYTES {
        return Err("frame is too large".into());
    }

    let plugin = if !req.id.is_empty() {
        fx_plugin_api::plugin::plugin(&req.id)
    } else if !req.path.is_empty() {
        let report = fx_ofx::load_path(&PathBuf::from(&req.path));
        report
            .loaded
            .first()
            .and_then(|e| fx_plugin_api::plugin::plugin(&e.id))
    } else {
        None
    }
    .ok_or_else(|| "OFX plug-in not found (load it first or pass `id`)".to_string())?;

    let raw = base64::engine::general_purpose::STANDARD
        .decode(req.pixels.trim())
        .map_err(|_| "pixel data is not valid base64".to_string())?;
    if raw.len() != byte_len {
        return Err(format!("expected {byte_len} bytes of RGBA8, got {}", raw.len()));
    }

    // Convert straight RGBA8 -> premultiplied f32 RGBA.
    let mut pixels: Vec<[f32; 4]> = raw
        .chunks_exact(4)
        .map(|px| {
            let a = f32::from(px[3]) / 255.0;
            [
                (f32::from(px[0]) / 255.0) * a,
                (f32::from(px[1]) / 255.0) * a,
                (f32::from(px[2]) / 255.0) * a,
                a,
            ]
        })
        .collect();

    let (flat, texts) = build_flat_params(plugin.manifest(), &req.params, req.width, req.height);
    let params = PluginParams { manifest: plugin.manifest(), flat: &flat, texts: &texts };
    let host = SimpleHost {
        input: PluginImage {
            width: req.width,
            height: req.height,
            pixels: pixels.clone(),
            origin: [0.0, 0.0],
            scale: 1.0,
        },
        flat: flat.clone(),
        texts: texts.clone(),
        fps: if req.fps.is_finite() && req.fps > 0.0 { req.fps } else { 30.0 },
        time: if req.time.is_finite() { req.time } else { 0.0 },
        instance_key: if req.instance == 0 { 1 } else { req.instance },
    };

    let mut frame = PluginFrame {
        width: req.width,
        height: req.height,
        pixels: &mut pixels,
        scale: 1.0,
        origin: [0.0, 0.0],
        layer_size: [f64::from(req.width), f64::from(req.height)],
    };
    plugin.render_v2(&mut frame, &params, host.time, &host)?;

    // Convert premultiplied f32 RGBA -> straight RGBA8.
    let mut out = Vec::with_capacity(byte_len);
    for [r, g, b, a] in pixels {
        let a = a.clamp(0.0, 1.0);
        let (sr, sg, sb) = if a > 1e-6 {
            ((r / a).clamp(0.0, 1.0), (g / a).clamp(0.0, 1.0), (b / a).clamp(0.0, 1.0))
        } else {
            (0.0, 0.0, 0.0)
        };
        out.push((sr * 255.0).round() as u8);
        out.push((sg * 255.0).round() as u8);
        out.push((sb * 255.0).round() as u8);
        out.push((a * 255.0).round() as u8);
    }

    Ok(base64::engine::general_purpose::STANDARD.encode(out))
}

fn build_flat_params(manifest: &PluginManifest, overrides: &[ParamSet], w: u32, h: u32) -> (Vec<f64>, Vec<String>) {
    let by_id: HashMap<&str, &ParamSet> = overrides
        .iter()
        .filter(|p| !p.id.is_empty())
        .map(|p| (p.id.as_str(), p))
        .collect();
    let by_idx: HashMap<usize, &ParamSet> = overrides
        .iter()
        .filter(|p| p.index > 0)
        .map(|p| (p.index, p))
        .collect();

    let mut flat = Vec::with_capacity(manifest.flat_len());
    let mut texts = Vec::new();

    for (i, p) in manifest.params.iter().enumerate() {
        let ov = by_id.get(p.id.as_str()).copied().or_else(|| by_idx.get(&(i + 1)).copied());
        match &p.kind {
            PluginParamKind::Slider { default, .. } | PluginParamKind::Angle { default } => {
                flat.push(ov.map(|o| o.value).unwrap_or(*default));
            }
            PluginParamKind::Checkbox { default } => {
                flat.push(ov.map(|o| if o.value != 0.0 { 1.0 } else { 0.0 }).unwrap_or(if *default { 1.0 } else { 0.0 }));
            }
            PluginParamKind::Popup { default, .. } => {
                flat.push(ov.map(|o| o.value).unwrap_or(f64::from(*default)));
            }
            PluginParamKind::Point { default } => {
                if let Some(o) = ov {
                    flat.push(o.x);
                    flat.push(o.y);
                } else {
                    flat.push(default[0] * f64::from(w));
                    flat.push(default[1] * f64::from(h));
                }
            }
            PluginParamKind::Color { default } => {
                if let Some(o) = ov {
                    flat.extend_from_slice(&[o.r, o.g, o.b, o.a]);
                } else {
                    flat.extend_from_slice(default);
                }
            }
            PluginParamKind::Point3 { default } => {
                if let Some(o) = ov {
                    flat.extend_from_slice(&[o.x, o.y, o.z]);
                } else {
                    flat.extend_from_slice(default);
                }
            }
            PluginParamKind::Layer => {
                flat.push(-1.0);
            }
            PluginParamKind::Text { default } | PluginParamKind::Hidden { default } => {
                texts.push(ov.map(|o| o.text.clone()).unwrap_or_else(|| default.clone()));
            }
        }
    }
    (flat, texts)
}
