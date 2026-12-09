//! Minimal standalone effect plug-in API for out-of-process OFX/AEX helpers.

pub mod plugin {
    use std::collections::HashSet;
    use std::sync::{Arc, OnceLock, RwLock};

    use serde::{Deserialize, Serialize};

    pub const PLUGIN_API_VERSION: u32 = 2;
    pub const MAX_PLUGINS: usize = 1024;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "lowercase")]
    pub enum PluginParamKind {
        Slider {
            default: f64,
            #[serde(default)]
            min: f64,
            #[serde(default = "hundred")]
            max: f64,
            #[serde(default, rename = "sliderMin")]
            slider_min: Option<f64>,
            #[serde(default, rename = "sliderMax")]
            slider_max: Option<f64>,
            #[serde(default = "two")]
            decimals: u8,
            #[serde(default)]
            integer: bool,
        },
        Angle {
            #[serde(default)]
            default: f64,
        },
        Checkbox {
            #[serde(default)]
            default: bool,
        },
        Popup {
            options: Vec<String>,
            #[serde(default)]
            default: u32,
        },
        Point {
            #[serde(default = "centre")]
            default: [f64; 2],
        },
        Color {
            #[serde(default = "white")]
            default: [f64; 4],
        },
        Point3 {
            #[serde(default)]
            default: [f64; 3],
        },
        Layer,
        Text {
            #[serde(default)]
            default: String,
        },
        Hidden {
            #[serde(default)]
            default: String,
        },
    }

    fn hundred() -> f64 {
        100.0
    }
    fn two() -> u8 {
        2
    }
    fn centre() -> [f64; 2] {
        [0.5, 0.5]
    }
    fn white() -> [f64; 4] {
        [1.0; 4]
    }

    impl PluginParamKind {
        pub fn width(&self) -> usize {
            match self {
                PluginParamKind::Point { .. } => 2,
                PluginParamKind::Point3 { .. } => 3,
                PluginParamKind::Color { .. } => 4,
                PluginParamKind::Text { .. } | PluginParamKind::Hidden { .. } => 0,
                _ => 1,
            }
        }
        pub fn is_text(&self) -> bool {
            matches!(self, PluginParamKind::Text { .. } | PluginParamKind::Hidden { .. })
        }
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct PluginParam {
        pub id: String,
        pub name: String,
        #[serde(default)]
        pub group: String,
        #[serde(flatten)]
        pub kind: PluginParamKind,
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct PluginManifest {
        pub api: u32,
        pub id: String,
        pub name: String,
        pub category: String,
        #[serde(default)]
        pub version: String,
        #[serde(default)]
        pub author: String,
        #[serde(default)]
        pub description: String,
        #[serde(default)]
        pub params: Vec<PluginParam>,
    }

    impl PluginManifest {
        pub fn validate(&self) -> Result<(), String> {
            let max_params: usize = if self.api >= 2 { 1024 } else { 256 };
            const MAX_TEXT: usize = 64 << 20;
            if !(1..=PLUGIN_API_VERSION).contains(&self.api) {
                return Err(format!("plug-in `{}` targets unsupported API {}", self.id, self.api));
            }
            let ok_id = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !ok_id(&self.id) || self.id.starts_with("ec.") {
                return Err(format!("bad plug-in id `{}`", self.id));
            }
            if self.name.trim().is_empty() || self.category.trim().is_empty() {
                return Err(format!("plug-in `{}` needs a name and a category", self.id));
            }
            if self.params.len() > max_params {
                return Err(format!("plug-in `{}` has too many parameters ({})", self.id, self.params.len()));
            }
            let mut seen = HashSet::new();
            for p in &self.params {
                if p.id.is_empty() || !p.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || !seen.insert(p.id.as_str()) {
                    return Err(format!("plug-in `{}`: bad or duplicate parameter id `{}`", self.id, p.id));
                }
                if let PluginParamKind::Popup { options, default } = &p.kind
                    && (options.is_empty() || *default as usize >= options.len())
                {
                    return Err(format!("plug-in `{}`: invalid popup `{}`", self.id, p.id));
                }
                if let PluginParamKind::Text { default } | PluginParamKind::Hidden { default } = &p.kind
                    && default.len() > MAX_TEXT
                {
                    return Err(format!("plug-in `{}`: text default too large", self.id));
                }
            }
            Ok(())
        }

        pub fn flat_len(&self) -> usize {
            self.params.iter().map(|p| p.kind.width()).sum()
        }
    }

    pub struct PluginFrame<'a> {
        pub width: u32,
        pub height: u32,
        pub pixels: &'a mut [[f32; 4]],
        pub scale: f64,
        pub origin: [f64; 2],
        pub layer_size: [f64; 2],
    }

    #[derive(Clone, Debug, Default)]
    pub struct PluginImage {
        pub width: u32,
        pub height: u32,
        pub pixels: Vec<[f32; 4]>,
        pub origin: [f64; 2],
        pub scale: f64,
    }

    pub trait PluginHost {
        fn input_at(&self, layer_time: f64) -> Option<PluginImage>;
        fn layer_input(&self, param_id: &str, layer_time: f64) -> Option<PluginImage>;
        fn params_at(&self, layer_time: f64) -> Option<(Vec<f64>, Vec<String>)>;
        fn frame_rate(&self) -> f64;
        fn time(&self) -> f64;
        fn instance_key(&self) -> u64 {
            0
        }
        fn frame_range(&self) -> Option<(f64, f64)> {
            None
        }
    }

    pub struct PluginParams<'a> {
        pub manifest: &'a PluginManifest,
        pub flat: &'a [f64],
        pub texts: &'a [String],
    }

    impl PluginParams<'_> {
        fn slot(&self, id: &str) -> Option<&[f64]> {
            let mut at = 0;
            for p in &self.manifest.params {
                let w = p.kind.width();
                if p.id == id {
                    return self.flat.get(at..at + w);
                }
                at += w;
            }
            None
        }
        pub fn f(&self, id: &str) -> f64 {
            self.slot(id).and_then(|s| s.first().copied()).unwrap_or(0.0)
        }
        pub fn b(&self, id: &str) -> bool {
            self.f(id) != 0.0
        }
        pub fn point(&self, id: &str) -> [f64; 2] {
            self.slot(id).and_then(|s| Some([*s.first()?, *s.get(1)?])).unwrap_or([0.0; 2])
        }
        pub fn point3(&self, id: &str) -> [f64; 3] {
            self.slot(id).and_then(|s| Some([*s.first()?, *s.get(1)?, *s.get(2)?])).unwrap_or([0.0; 3])
        }
        pub fn color(&self, id: &str) -> [f64; 4] {
            self.slot(id).and_then(|s| Some([*s.first()?, *s.get(1)?, *s.get(2)?, *s.get(3)?])).unwrap_or([1.0; 4])
        }
        pub fn layer(&self, id: &str) -> Option<u64> {
            self.slot(id).and_then(|s| s.first().copied()).filter(|v| *v >= 0.0).map(|v| v as u64)
        }
        pub fn text(&self, id: &str) -> &str {
            let mut at = 0;
            for p in &self.manifest.params {
                if p.kind.is_text() {
                    if p.id == id {
                        return self.texts.get(at).map(String::as_str).unwrap_or("");
                    }
                    at += 1;
                }
            }
            ""
        }
    }

    pub trait EffectPlugin: Send + Sync {
        fn manifest(&self) -> &PluginManifest;
        fn render(&self, frame: &mut PluginFrame, params: &PluginParams, time: f64) -> Result<(), String>;
        fn source(&self) -> String {
            "built-in".into()
        }
        fn padding(&self, _params: &PluginParams, _time: f64, _scale: f64, _layer_size: [f64; 2], _instance_key: u64) -> u32 {
            0
        }
        fn render_v2(&self, frame: &mut PluginFrame, params: &PluginParams, time: f64, _host: &dyn PluginHost) -> Result<(), String> {
            self.render(frame, params, time)
        }
    }

    fn registry() -> &'static RwLock<Vec<Arc<dyn EffectPlugin>>> {
        static REG: OnceLock<RwLock<Vec<Arc<dyn EffectPlugin>>>> = OnceLock::new();
        REG.get_or_init(|| RwLock::new(Vec::new()))
    }

    pub fn register_plugin(plugin: Arc<dyn EffectPlugin>) -> Result<(), String> {
        plugin.manifest().validate()?;
        let mut guard = registry().write().map_err(|_| "plugin registry lock poisoned".to_string())?;
        if guard.len() >= MAX_PLUGINS {
            return Err(format!("too many plug-ins registered (max {MAX_PLUGINS})"));
        }
        if guard.iter().any(|p| p.manifest().id == plugin.manifest().id) {
            return Err(format!("plug-in `{}` is already registered", plugin.manifest().id));
        }
        guard.push(plugin);
        Ok(())
    }

    pub fn plugin(id: &str) -> Option<Arc<dyn EffectPlugin>> {
        registry()
            .read()
            .ok()
            .and_then(|g| g.iter().find(|p| p.manifest().id == id).cloned())
    }

    pub fn list_plugins() -> Vec<Arc<dyn EffectPlugin>> {
        registry().read().map(|g| g.clone()).unwrap_or_default()
    }
}
