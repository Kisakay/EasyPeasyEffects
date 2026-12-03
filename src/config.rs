//! Configuration (`$XDG_CONFIG_HOME/easypeasyeffects/config.toml`) et presets
//! (`…/presets/<nom>.toml`). Le daemon est le seul à écrire ces fichiers.

use crate::model::*;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_NAME: &str = "Microphone (EasyPeasyEffects)";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Nom du micro virtuel dans les applications.
    pub name: String,
    /// Micro lu (nom de nœud PipeWire) ; absent = micro par défaut du système.
    pub input: Option<String>,
    /// Sortie qui reçoit aussi le micro traité (ex. un strip VeeMeeter).
    pub target: Option<String>,
    pub bypass: bool,
    pub input_gain_db: f32,
    pub output_gain_db: f32,
    /// Dernier preset chargé ou enregistré (affichage seulement).
    pub preset: Option<String>,
    #[serde(rename = "effect")]
    pub effects: Vec<Effect>,
}

impl Default for Config {
    fn default() -> Config {
        let mut cfg = Config {
            name: DEFAULT_NAME.into(),
            input: None,
            target: None,
            bypass: false,
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            preset: None,
            effects: vec![],
        };
        cfg.set_chain(builtin("Clean voice").expect("built-in preset"));
        cfg
    }
}

/// Contenu d'un preset : la chaîne et les gains, pas les périphériques.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PresetFile {
    pub input_gain_db: f32,
    pub output_gain_db: f32,
    #[serde(rename = "effect")]
    pub effects: Vec<Effect>,
}

impl Default for PresetFile {
    fn default() -> PresetFile {
        PresetFile { input_gain_db: 0.0, output_gain_db: 0.0, effects: vec![] }
    }
}

pub const BUILTIN: [&str; 4] = ["Clean voice", "Broadcast", "Light", "Flat"];

/// Presets fournis avec l'application.
pub fn builtin(name: &str) -> Option<PresetFile> {
    let fx = |kind: EffectKind, enabled: bool, edit: &dyn Fn(&mut Params)| {
        let mut params = Params::default_for(kind);
        edit(&mut params);
        Effect { id: String::new(), enabled, params }
    };
    let none = |_: &mut Params| {};
    let set = |pairs: &'static [(&'static str, f32)]| {
        move |p: &mut Params| {
            for (k, v) in pairs {
                let _ = p.set(k, *v);
            }
        }
    };
    let effects = match name {
        "Clean voice" => vec![
            fx(EffectKind::Denoise, true, &none),
            fx(EffectKind::Gate, false, &none),
            fx(EffectKind::Equalizer, true, &set(&[("b3.gain", 0.0), ("b4.gain", 1.5)])),
            fx(EffectKind::Compressor, true, &none),
            fx(EffectKind::AutoGain, false, &none),
            fx(EffectKind::Limiter, true, &none),
        ],
        "Broadcast" => vec![
            fx(EffectKind::Denoise, true, &none),
            fx(EffectKind::Gate, true, &set(&[("threshold_db", -50.0), ("range_db", -24.0)])),
            fx(
                EffectKind::Equalizer,
                true,
                &set(&[("b1.freq", 90.0), ("b2.freq", 150.0), ("b2.gain", 2.0), ("b4.gain", 3.0), ("b5.gain", 2.0)]),
            ),
            fx(
                EffectKind::Compressor,
                true,
                &set(&[("threshold_db", -24.0), ("ratio", 4.0), ("attack_ms", 5.0), ("makeup_db", 6.0)]),
            ),
            fx(EffectKind::AutoGain, true, &set(&[("target_db", -18.0)])),
            fx(EffectKind::Limiter, true, &set(&[("ceiling_db", -1.0)])),
        ],
        "Light" => vec![fx(EffectKind::Denoise, true, &none), fx(EffectKind::Limiter, true, &none)],
        "Flat" => vec![],
        _ => return None,
    };
    Some(PresetFile { input_gain_db: 0.0, output_gain_db: 0.0, effects })
}

pub fn default_path() -> PathBuf {
    config_dir().join("config.toml")
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("easypeasyeffects")
}

pub fn presets_dir() -> PathBuf {
    config_dir().join("presets")
}

/// Nom de preset utilisable comme nom de fichier.
pub fn check_preset_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 64 {
        return Err("a preset name needs 1 to 64 characters".into());
    }
    if name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return Err(format!("invalid preset name {name:?}"));
    }
    Ok(name)
}

/// Écrit d'abord un fichier temporaire : un arrêt brutal ne laisse jamais un fichier à moitié écrit.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

impl Config {
    /// `None` : pas encore de fichier (premier lancement).
    pub fn load(path: &Path) -> Result<Option<Config>> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let mut cfg: Config = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        cfg.sanitize();
        Ok(Some(cfg))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let body = toml::to_string_pretty(self).context("serializing the config")?;
        let text = format!(
            "# EasyPeasyEffects configuration — written by the daemon; edits are picked up on restart.\n\n{body}"
        );
        write_atomic(path, &text)
    }

    /// Répare une config éditée à la main : bornes, identifiants uniques, taille de la chaîne.
    pub fn sanitize(&mut self) {
        if self.name.trim().is_empty() {
            self.name = DEFAULT_NAME.into();
        }
        self.input_gain_db = clamp_gain(self.input_gain_db);
        self.output_gain_db = clamp_gain(self.output_gain_db);
        self.effects.truncate(MAX_EFFECTS);
        let mut seen: Vec<String> = vec![];
        for i in 0..self.effects.len() {
            self.effects[i].params.sanitize();
            let id = self.effects[i].id.trim().to_string();
            if id.is_empty() || seen.contains(&id) || !valid_id(&id) {
                let fresh = self.fresh_id_excluding(self.effects[i].kind(), &seen);
                self.effects[i].id = fresh;
            }
            seen.push(self.effects[i].id.clone());
        }
    }

    fn fresh_id_excluding(&self, kind: EffectKind, taken: &[String]) -> String {
        (1..)
            .map(|n| format!("{}{n}", kind.short()))
            .find(|id| !taken.contains(id) && !self.effects.iter().any(|e| &e.id == id))
            .expect("unbounded")
    }

    pub fn fresh_id(&self, kind: EffectKind) -> String {
        self.fresh_id_excluding(kind, &[])
    }

    pub fn effect(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    fn effect_mut(&mut self, id: &str) -> Result<&mut Effect, String> {
        self.effects.iter_mut().find(|e| e.id == id).ok_or_else(|| format!("no effect {id}"))
    }

    /// Remplace la chaîne par celle d'un preset (nouveaux identifiants).
    pub fn set_chain(&mut self, p: PresetFile) {
        self.input_gain_db = clamp_gain(p.input_gain_db);
        self.output_gain_db = clamp_gain(p.output_gain_db);
        self.effects = vec![];
        for mut e in p.effects.into_iter().take(MAX_EFFECTS) {
            e.params.sanitize();
            e.id = self.fresh_id(e.kind());
            self.effects.push(e);
        }
    }

    pub fn to_preset(&self) -> PresetFile {
        PresetFile {
            input_gain_db: self.input_gain_db,
            output_gain_db: self.output_gain_db,
            effects: self.effects.clone(),
        }
    }

    /// Applique une commande qui ne touche que la config. `Ok(true)` : quelque chose a changé.
    pub fn apply(&mut self, cmd: &Command) -> Result<bool, String> {
        let before = self.clone();
        match cmd {
            Command::SetInput { device } => self.input = device.clone().filter(|d| !d.is_empty()),
            Command::SetTarget { sink } => self.target = sink.clone().filter(|d| !d.is_empty()),
            Command::SetName { name } => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("the microphone needs a name".into());
                }
                self.name = name.chars().take(80).collect();
            }
            Command::Bypass { on } => self.bypass = on.unwrap_or(!self.bypass),
            Command::Gain { stage, db } => {
                if !db.is_finite() {
                    return Err("gain: not a number".into());
                }
                match stage {
                    Stage::Input => self.input_gain_db = clamp_gain(*db),
                    Stage::Output => self.output_gain_db = clamp_gain(*db),
                }
            }
            Command::AddEffect { kind, index } => {
                if self.effects.len() >= MAX_EFFECTS {
                    return Err(format!("the chain is full ({MAX_EFFECTS} effects)"));
                }
                let e = Effect { id: self.fresh_id(*kind), enabled: true, params: Params::default_for(*kind) };
                let at = index.unwrap_or(self.effects.len()).min(self.effects.len());
                self.effects.insert(at, e);
            }
            Command::RemoveEffect { id } => {
                let before = self.effects.len();
                self.effects.retain(|e| &e.id != id);
                if self.effects.len() == before {
                    return Err(format!("no effect {id}"));
                }
            }
            Command::MoveEffect { id, delta } => {
                let i = self.effects.iter().position(|e| &e.id == id).ok_or_else(|| format!("no effect {id}"))?;
                let j = (i as i64 + *delta as i64).clamp(0, self.effects.len() as i64 - 1) as usize;
                let e = self.effects.remove(i);
                self.effects.insert(j, e);
            }
            Command::Enable { id, on } => {
                let e = self.effect_mut(id)?;
                e.enabled = on.unwrap_or(!e.enabled);
            }
            Command::SetParam { id, param, value } => {
                self.effect_mut(id)?.params.set(param, *value)?;
            }
            Command::AddBand { id } => {
                let e = self.effect_mut(id)?;
                let Params::Equalizer { bands } = &mut e.params else {
                    return Err(format!("{id} is not an equalizer"));
                };
                if bands.len() >= MAX_BANDS {
                    return Err(format!("an equalizer has at most {MAX_BANDS} bands"));
                }
                // Nouvelle bande entre la dernière et 16 kHz.
                let last = bands.last().map_or(500.0, |b| b.freq);
                let freq = (last * 2.0).min(16_000.0);
                bands.push(Band { kind: BandKind::Peak, freq, gain_db: 0.0, q: 1.0 });
            }
            Command::RemoveBand { id, band } => {
                let e = self.effect_mut(id)?;
                let Params::Equalizer { bands } = &mut e.params else {
                    return Err(format!("{id} is not an equalizer"));
                };
                if *band == 0 || *band > bands.len() {
                    return Err(format!("no band {band}"));
                }
                bands.remove(band - 1);
            }
            Command::ResetEffect { id } => {
                let e = self.effect_mut(id)?;
                e.params = Params::default_for(e.kind());
            }
            _ => return Ok(false),
        }
        let changed = *self != before;
        if changed && self.effects != before.effects {
            // La chaîne ne correspond plus au preset chargé.
            self.preset = None;
        }
        Ok(changed)
    }
}

fn clamp_gain(db: f32) -> f32 {
    if db.is_finite() { db.clamp(MIN_GAIN_DB, MAX_GAIN_DB) } else { 0.0 }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

// ------------------------------------------------------------------- presets

pub fn list_presets() -> Vec<Preset> {
    let mut out: Vec<Preset> = BUILTIN.iter().map(|n| Preset { name: n.to_string(), builtin: true }).collect();
    let mut user: Vec<String> = std::fs::read_dir(presets_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "toml").then(|| p.file_stem()?.to_str().map(str::to_string))?
        })
        .filter(|n| !BUILTIN.contains(&n.as_str()))
        .collect();
    user.sort_by_key(|n| n.to_lowercase());
    out.extend(user.into_iter().map(|name| Preset { name, builtin: false }));
    out
}

pub fn load_preset(name: &str) -> Result<PresetFile, String> {
    let name = check_preset_name(name)?;
    if let Some(p) = builtin(name) {
        return Ok(p);
    }
    let path = presets_dir().join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("preset {name}: {e}"))?;
    toml::from_str(&text).map_err(|e| format!("preset {name}: {e}"))
}

pub fn save_preset(name: &str, preset: &PresetFile) -> Result<(), String> {
    let name = check_preset_name(name)?;
    if BUILTIN.contains(&name) {
        return Err(format!("{name} is a built-in preset; pick another name"));
    }
    let body = toml::to_string_pretty(preset).map_err(|e| e.to_string())?;
    write_atomic(&presets_dir().join(format!("{name}.toml")), &format!("# EasyPeasyEffects preset\n\n{body}"))
        .map_err(|e| format!("{e:#}"))
}

pub fn delete_preset(name: &str) -> Result<(), String> {
    let name = check_preset_name(name)?;
    if BUILTIN.contains(&name) {
        return Err(format!("{name} is a built-in preset"));
    }
    std::fs::remove_file(presets_dir().join(format!("{name}.toml"))).map_err(|e| format!("preset {name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'exemple de `docs/configuration.md` se charge tel quel.
    #[test]
    fn documented_example_parses() {
        let doc = include_str!("../docs/configuration.md");
        let start = doc.find("```toml\n").expect("toml block") + 8;
        let end = start + doc[start..].find("```").expect("end of block");
        let mut cfg: Config = toml::from_str(&doc[start..end]).expect("documented config");
        cfg.sanitize();
        let kinds: Vec<EffectKind> = cfg.effects.iter().map(|e| e.kind()).collect();
        assert_eq!(kinds, [EffectKind::Denoise, EffectKind::Equalizer, EffectKind::Limiter]);
        let Params::Equalizer { bands } = &cfg.effects[1].params else { panic!("not an equalizer") };
        assert_eq!(bands.len(), 1);
    }

    #[test]
    fn default_is_clean_voice() {
        let c = Config::default();
        assert_eq!(c.effects.first().map(|e| e.kind()), Some(EffectKind::Denoise));
        let ids: Vec<&str> = c.effects.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["denoise1", "gate1", "eq1", "comp1", "autogain1", "limiter1"]);
    }

    #[test]
    fn builtins_are_valid() {
        for name in BUILTIN {
            let mut c = Config::default();
            c.set_chain(builtin(name).unwrap());
            let before = c.clone();
            c.sanitize();
            assert_eq!(c, before, "{name} is not already sane");
        }
    }

    #[test]
    fn roundtrip_toml() {
        let c = Config {
            input: Some("alsa_input.usb-mic".into()),
            target: Some("veemeeter.vi3".into()),
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("[[effect]]"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn sanitize_repairs_ids_and_ranges() {
        let text = r#"
            input_gain_db = 400.0
            [[effect]]
            id = "x"
            type = "gate"
            threshold_db = -500.0
            range_db = -30.0
            attack_ms = 2.0
            hold_ms = 10.0
            release_ms = 100.0
            [[effect]]
            id = "x"
            type = "pitch"
            semitones = 3.0
            [[effect]]
            id = "bad id!"
            type = "limiter"
            ceiling_db = -1.0
            release_ms = 50.0
        "#;
        let mut c: Config = toml::from_str(text).unwrap();
        c.sanitize();
        assert_eq!(c.input_gain_db, MAX_GAIN_DB);
        assert_eq!(c.effects[0].params.get("threshold_db"), Some(-80.0));
        let ids: Vec<&str> = c.effects.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["x", "pitch1", "limiter1"]);
        assert_eq!(c.name, DEFAULT_NAME);
    }

    #[test]
    fn commands_edit_the_chain() {
        let mut c = Config::default();
        c.set_chain(builtin("Flat").unwrap());
        c.preset = Some("Flat".into());
        assert_eq!(c.apply(&Command::AddEffect { kind: EffectKind::Gate, index: None }), Ok(true));
        assert_eq!(c.preset, None, "editing the chain forgets the preset");
        assert_eq!(c.apply(&Command::AddEffect { kind: EffectKind::Denoise, index: Some(0) }), Ok(true));
        assert_eq!(c.effects[0].id, "denoise1");
        assert_eq!(c.apply(&Command::MoveEffect { id: "denoise1".into(), delta: 5 }), Ok(true));
        assert_eq!(c.effects[1].id, "denoise1");
        assert_eq!(c.apply(&Command::Enable { id: "gate1".into(), on: Some(false) }), Ok(true));
        assert_eq!(c.apply(&Command::Enable { id: "gate1".into(), on: Some(false) }), Ok(false));
        assert!(c.apply(&Command::SetParam { id: "gate1".into(), param: "hold_ms".into(), value: 50.0 }).unwrap());
        assert!(c.apply(&Command::RemoveEffect { id: "nope".into() }).is_err());
        assert_eq!(c.apply(&Command::RemoveEffect { id: "gate1".into() }), Ok(true));
        assert_eq!(c.effects.len(), 1);
    }

    #[test]
    fn bands_can_be_added_and_removed() {
        let mut c = Config::default();
        c.apply(&Command::AddBand { id: "eq1".into() }).unwrap();
        let Params::Equalizer { bands } = &c.effect("eq1").unwrap().params else { panic!() };
        assert_eq!(bands.len(), 6);
        c.apply(&Command::RemoveBand { id: "eq1".into(), band: 1 }).unwrap();
        let Params::Equalizer { bands } = &c.effect("eq1").unwrap().params else { panic!() };
        assert_eq!(bands[0].kind, BandKind::LowShelf);
        assert!(c.apply(&Command::RemoveBand { id: "eq1".into(), band: 0 }).is_err());
        assert!(c.apply(&Command::AddBand { id: "comp1".into() }).is_err());
    }

    #[test]
    fn preset_names_are_checked() {
        assert!(check_preset_name("My voice").is_ok());
        assert!(check_preset_name("../etc").is_err());
        assert!(check_preset_name(".hidden").is_err());
        assert!(check_preset_name("  ").is_err());
    }
}
