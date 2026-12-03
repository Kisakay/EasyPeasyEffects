//! Types partagés par le daemon, la fenêtre et `ctl` : la chaîne d'effets,
//! les commandes et les messages du socket.

use serde::{Deserialize, Serialize};

/// Nombre maximal de bandes d'égaliseur (tableau fixe côté temps réel).
pub const MAX_BANDS: usize = 16;
/// Nombre maximal d'effets dans la chaîne (VU-mètres par effet).
pub const MAX_EFFECTS: usize = 16;
/// Débit de traitement : RNNoise travaille à 48 kHz, PipeWire rééchantillonne au besoin.
pub const RATE: u32 = 48_000;

pub const MIN_GAIN_DB: f32 = -24.0;
pub const MAX_GAIN_DB: f32 = 24.0;

// ------------------------------------------------------------------ effets

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Denoise,
    Gate,
    Equalizer,
    Compressor,
    AutoGain,
    Pitch,
    Limiter,
}

impl EffectKind {
    pub const ALL: [EffectKind; 7] = [
        EffectKind::Denoise,
        EffectKind::Gate,
        EffectKind::Equalizer,
        EffectKind::Compressor,
        EffectKind::AutoGain,
        EffectKind::Pitch,
        EffectKind::Limiter,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Denoise => "Noise suppression",
            EffectKind::Gate => "Noise gate",
            EffectKind::Equalizer => "Equalizer",
            EffectKind::Compressor => "Compressor",
            EffectKind::AutoGain => "Auto gain",
            EffectKind::Pitch => "Pitch",
            EffectKind::Limiter => "Limiter",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            EffectKind::Denoise => "RNNoise: removes fans, keyboard and hum from your voice",
            EffectKind::Gate => "Mutes the mic between your sentences",
            EffectKind::Equalizer => "Shapes the tone: low cut, warmth, presence",
            EffectKind::Compressor => "Evens out loud and quiet parts",
            EffectKind::AutoGain => "Keeps your voice at the same loudness",
            EffectKind::Pitch => "Raises or lowers your voice",
            EffectKind::Limiter => "Never lets the signal clip",
        }
    }

    /// Préfixe des identifiants (`eq1`, `gate2`…).
    pub fn short(self) -> &'static str {
        match self {
            EffectKind::Denoise => "denoise",
            EffectKind::Gate => "gate",
            EffectKind::Equalizer => "eq",
            EffectKind::Compressor => "comp",
            EffectKind::AutoGain => "autogain",
            EffectKind::Pitch => "pitch",
            EffectKind::Limiter => "limiter",
        }
    }

    pub fn parse(s: &str) -> Option<EffectKind> {
        let s = s.to_ascii_lowercase().replace(['-', ' '], "_");
        EffectKind::ALL.into_iter().find(|k| {
            k.short() == s
                || format!("{k:?}").to_ascii_lowercase() == s.replace('_', "")
                || (s == "rnnoise" && *k == EffectKind::Denoise)
                || (s == "agc" && *k == EffectKind::AutoGain)
        })
    }

    /// Ce que mesure le VU-mètre d'activité de l'effet.
    pub fn activity(self) -> Activity {
        match self {
            EffectKind::Gate | EffectKind::Compressor | EffectKind::Limiter => Activity::Reduction,
            EffectKind::AutoGain => Activity::Gain,
            EffectKind::Denoise => Activity::Voice,
            EffectKind::Equalizer | EffectKind::Pitch => Activity::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity {
    /// Réduction de gain en dB (≥ 0).
    Reduction,
    /// Gain appliqué en dB.
    Gain,
    /// Probabilité de voix 0..1.
    Voice,
    None,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    LowCut,
    LowShelf,
    Peak,
    HighShelf,
    HighCut,
}

impl BandKind {
    pub const ALL: [BandKind; 5] =
        [BandKind::LowCut, BandKind::LowShelf, BandKind::Peak, BandKind::HighShelf, BandKind::HighCut];

    pub fn label(self) -> &'static str {
        match self {
            BandKind::LowCut => "Low cut",
            BandKind::LowShelf => "Low shelf",
            BandKind::Peak => "Peak",
            BandKind::HighShelf => "High shelf",
            BandKind::HighCut => "High cut",
        }
    }

    /// Le gain n'a pas de sens pour un filtre coupe-bas / coupe-haut.
    pub fn has_gain(self) -> bool {
        !matches!(self, BandKind::LowCut | BandKind::HighCut)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub kind: BandKind,
    pub freq: f32,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default = "default_q")]
    pub q: f32,
}

fn default_q() -> f32 {
    0.71
}

/// Réglages d'un effet. Les valeurs sont toujours bornées par `specs()`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Params {
    Denoise {
        /// Part du signal débruité (1 = 100 %).
        mix: f32,
        /// En dessous de cette probabilité de voix, le micro est coupé (0 = jamais).
        vad_threshold: f32,
    },
    Gate {
        threshold_db: f32,
        /// Atténuation quand la porte est fermée (dB négatifs).
        range_db: f32,
        attack_ms: f32,
        hold_ms: f32,
        release_ms: f32,
    },
    Equalizer {
        bands: Vec<Band>,
    },
    Compressor {
        threshold_db: f32,
        ratio: f32,
        knee_db: f32,
        attack_ms: f32,
        release_ms: f32,
        makeup_db: f32,
    },
    AutoGain {
        /// Niveau RMS visé (dBFS).
        target_db: f32,
        max_gain_db: f32,
        /// Temps pour corriger l'écart (secondes).
        speed_s: f32,
        /// En dessous, le gain ne bouge plus (silence, respiration).
        silence_db: f32,
    },
    Pitch {
        semitones: f32,
    },
    Limiter {
        ceiling_db: f32,
        release_ms: f32,
    },
}

/// Un réglage affichable : bornes, pas et unité.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: String,
    pub label: String,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub unit: &'static str,
}

fn spec(name: &str, label: &str, min: f32, max: f32, step: f32, unit: &'static str) -> ParamSpec {
    ParamSpec { name: name.into(), label: label.into(), min, max, step, unit }
}

impl Params {
    pub fn default_for(kind: EffectKind) -> Params {
        match kind {
            EffectKind::Denoise => Params::Denoise { mix: 1.0, vad_threshold: 0.0 },
            EffectKind::Gate => {
                Params::Gate { threshold_db: -45.0, range_db: -30.0, attack_ms: 2.0, hold_ms: 150.0, release_ms: 120.0 }
            }
            EffectKind::Equalizer => Params::Equalizer {
                bands: vec![
                    Band { kind: BandKind::LowCut, freq: 80.0, gain_db: 0.0, q: 0.71 },
                    Band { kind: BandKind::LowShelf, freq: 200.0, gain_db: 0.0, q: 0.71 },
                    Band { kind: BandKind::Peak, freq: 1000.0, gain_db: 0.0, q: 1.0 },
                    Band { kind: BandKind::Peak, freq: 4000.0, gain_db: 0.0, q: 1.0 },
                    Band { kind: BandKind::HighShelf, freq: 8000.0, gain_db: 0.0, q: 0.71 },
                ],
            },
            EffectKind::Compressor => Params::Compressor {
                threshold_db: -20.0,
                ratio: 3.0,
                knee_db: 6.0,
                attack_ms: 10.0,
                release_ms: 120.0,
                makeup_db: 3.0,
            },
            EffectKind::AutoGain => {
                Params::AutoGain { target_db: -20.0, max_gain_db: 18.0, speed_s: 2.0, silence_db: -50.0 }
            }
            EffectKind::Pitch => Params::Pitch { semitones: 0.0 },
            EffectKind::Limiter => Params::Limiter { ceiling_db: -1.0, release_ms: 60.0 },
        }
    }

    pub fn kind(&self) -> EffectKind {
        match self {
            Params::Denoise { .. } => EffectKind::Denoise,
            Params::Gate { .. } => EffectKind::Gate,
            Params::Equalizer { .. } => EffectKind::Equalizer,
            Params::Compressor { .. } => EffectKind::Compressor,
            Params::AutoGain { .. } => EffectKind::AutoGain,
            Params::Pitch { .. } => EffectKind::Pitch,
            Params::Limiter { .. } => EffectKind::Limiter,
        }
    }

    /// Réglages numériques (hors bandes d'égaliseur : `b<N>.freq|gain|q|kind`).
    pub fn specs(&self) -> Vec<ParamSpec> {
        match self {
            Params::Denoise { .. } => vec![
                spec("mix", "Strength", 0.0, 1.0, 0.01, "%"),
                spec("vad_threshold", "Voice threshold", 0.0, 0.95, 0.01, "%"),
            ],
            Params::Gate { .. } => vec![
                spec("threshold_db", "Threshold", -80.0, 0.0, 0.5, "dB"),
                spec("range_db", "Reduction", -90.0, 0.0, 0.5, "dB"),
                spec("attack_ms", "Attack", 0.1, 50.0, 0.1, "ms"),
                spec("hold_ms", "Hold", 0.0, 1000.0, 5.0, "ms"),
                spec("release_ms", "Release", 5.0, 1000.0, 5.0, "ms"),
            ],
            Params::Equalizer { .. } => vec![],
            Params::Compressor { .. } => vec![
                spec("threshold_db", "Threshold", -60.0, 0.0, 0.5, "dB"),
                spec("ratio", "Ratio", 1.0, 20.0, 0.1, ":1"),
                spec("knee_db", "Knee", 0.0, 24.0, 0.5, "dB"),
                spec("attack_ms", "Attack", 0.1, 200.0, 0.1, "ms"),
                spec("release_ms", "Release", 5.0, 2000.0, 5.0, "ms"),
                spec("makeup_db", "Makeup", 0.0, 24.0, 0.5, "dB"),
            ],
            Params::AutoGain { .. } => vec![
                spec("target_db", "Target", -40.0, -6.0, 0.5, "dB"),
                spec("max_gain_db", "Max gain", 0.0, 36.0, 0.5, "dB"),
                spec("speed_s", "Speed", 0.2, 10.0, 0.1, "s"),
                spec("silence_db", "Silence below", -80.0, -20.0, 0.5, "dB"),
            ],
            Params::Pitch { .. } => vec![spec("semitones", "Semitones", -12.0, 12.0, 0.1, "st")],
            Params::Limiter { .. } => vec![
                spec("ceiling_db", "Ceiling", -12.0, 0.0, 0.1, "dB"),
                spec("release_ms", "Release", 5.0, 500.0, 1.0, "ms"),
            ],
        }
    }

    fn slot(&mut self, name: &str) -> Option<&mut f32> {
        Some(match (self, name) {
            (Params::Denoise { mix, .. }, "mix") => mix,
            (Params::Denoise { vad_threshold, .. }, "vad_threshold") => vad_threshold,
            (Params::Gate { threshold_db, .. }, "threshold_db") => threshold_db,
            (Params::Gate { range_db, .. }, "range_db") => range_db,
            (Params::Gate { attack_ms, .. }, "attack_ms") => attack_ms,
            (Params::Gate { hold_ms, .. }, "hold_ms") => hold_ms,
            (Params::Gate { release_ms, .. }, "release_ms") => release_ms,
            (Params::Compressor { threshold_db, .. }, "threshold_db") => threshold_db,
            (Params::Compressor { ratio, .. }, "ratio") => ratio,
            (Params::Compressor { knee_db, .. }, "knee_db") => knee_db,
            (Params::Compressor { attack_ms, .. }, "attack_ms") => attack_ms,
            (Params::Compressor { release_ms, .. }, "release_ms") => release_ms,
            (Params::Compressor { makeup_db, .. }, "makeup_db") => makeup_db,
            (Params::AutoGain { target_db, .. }, "target_db") => target_db,
            (Params::AutoGain { max_gain_db, .. }, "max_gain_db") => max_gain_db,
            (Params::AutoGain { speed_s, .. }, "speed_s") => speed_s,
            (Params::AutoGain { silence_db, .. }, "silence_db") => silence_db,
            (Params::Pitch { semitones }, "semitones") => semitones,
            (Params::Limiter { ceiling_db, .. }, "ceiling_db") => ceiling_db,
            (Params::Limiter { release_ms, .. }, "release_ms") => release_ms,
            _ => return None,
        })
    }

    pub fn get(&self, name: &str) -> Option<f32> {
        if let Some((i, field)) = band_param(name) {
            let Params::Equalizer { bands } = self else { return None };
            let b = bands.get(i)?;
            return Some(match field {
                "freq" => b.freq,
                "gain" | "gain_db" => b.gain_db,
                "q" => b.q,
                "kind" | "type" => BandKind::ALL.iter().position(|k| *k == b.kind)? as f32,
                _ => return None,
            });
        }
        self.clone().slot(name).map(|v| *v)
    }

    /// Règle une valeur (bornée). Renvoie la valeur retenue.
    pub fn set(&mut self, name: &str, value: f32) -> Result<f32, String> {
        if !value.is_finite() {
            return Err(format!("{name}: not a number"));
        }
        if let Some((i, field)) = band_param(name) {
            let Params::Equalizer { bands } = self else { return Err(format!("unknown setting {name}")) };
            let Some(b) = bands.get_mut(i) else { return Err(format!("no band {}", i + 1)) };
            return Ok(match field {
                "freq" => {
                    b.freq = value.clamp(20.0, 20_000.0);
                    b.freq
                }
                "gain" | "gain_db" => {
                    b.gain_db = value.clamp(-24.0, 24.0);
                    b.gain_db
                }
                "q" => {
                    b.q = value.clamp(0.1, 10.0);
                    b.q
                }
                "kind" | "type" => {
                    let idx = (value.round().max(0.0) as usize).min(BandKind::ALL.len() - 1);
                    b.kind = BandKind::ALL[idx];
                    idx as f32
                }
                _ => return Err(format!("unknown band setting {field} (freq, gain, q, kind)")),
            });
        }
        let Some(spec) = self.specs().into_iter().find(|s| s.name == name) else {
            let names: Vec<String> = self.specs().into_iter().map(|s| s.name).collect();
            return Err(format!("unknown setting {name} (try: {})", names.join(", ")));
        };
        let v = value.clamp(spec.min, spec.max);
        *self.slot(name).ok_or_else(|| format!("unknown setting {name}"))? = v;
        Ok(v)
    }

    /// Ramène toutes les valeurs dans leurs bornes (config éditée à la main).
    pub fn sanitize(&mut self) {
        for s in self.specs() {
            if let Some(v) = self.slot(&s.name) {
                *v = if v.is_finite() { v.clamp(s.min, s.max) } else { s.min };
            }
        }
        if let Params::Equalizer { bands } = self {
            bands.truncate(MAX_BANDS);
            for b in bands {
                b.freq = if b.freq.is_finite() { b.freq.clamp(20.0, 20_000.0) } else { 1000.0 };
                b.gain_db = if b.gain_db.is_finite() { b.gain_db.clamp(-24.0, 24.0) } else { 0.0 };
                b.q = if b.q.is_finite() { b.q.clamp(0.1, 10.0) } else { 0.71 };
            }
        }
    }
}

/// `b3.gain` → (2, "gain") : bandes numérotées à partir de 1.
fn band_param(name: &str) -> Option<(usize, &str)> {
    let rest = name.strip_prefix('b')?;
    let (n, field) = rest.split_once('.')?;
    let n: usize = n.parse().ok()?;
    (n >= 1).then(|| (n - 1, field))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Effect {
    pub id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(flatten)]
    pub params: Params,
}

fn yes() -> bool {
    true
}

impl Effect {
    pub fn kind(&self) -> EffectKind {
        self.params.kind()
    }
}

/// Signature de structure : si elle change, la chaîne temps réel est reconstruite ;
/// sinon les réglages sont recopiés en place (sans coupure ni clic).
pub fn chain_signature(effects: &[Effect]) -> Vec<(String, EffectKind)> {
    effects.iter().map(|e| (e.id.clone(), e.kind())).collect()
}

// ----------------------------------------------------------------- commandes

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Input,
    Output,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Reçoit l'état (et les niveaux si `meters`) à chaque changement.
    Subscribe {
        meters: bool,
    },
    Ping {
        tag: u64,
    },
    /// Micro lu (nom de nœud) ; `None` = micro par défaut du système.
    SetInput {
        device: Option<String>,
    },
    /// Sortie où envoyer le micro traité en plus du micro virtuel (ex. un strip VeeMeeter).
    SetTarget {
        sink: Option<String>,
    },
    /// Nom du micro virtuel vu par les applications.
    SetName {
        name: String,
    },
    Bypass {
        on: Option<bool>,
    },
    Gain {
        stage: Stage,
        db: f32,
    },
    /// Ajoute un effet (à la fin par défaut).
    AddEffect {
        kind: EffectKind,
        index: Option<usize>,
    },
    RemoveEffect {
        id: String,
    },
    MoveEffect {
        id: String,
        delta: i32,
    },
    Enable {
        id: String,
        on: Option<bool>,
    },
    SetParam {
        id: String,
        param: String,
        value: f32,
    },
    AddBand {
        id: String,
    },
    /// Numéro de bande à partir de 1.
    RemoveBand {
        id: String,
        band: usize,
    },
    /// Remet un effet à ses réglages d'usine.
    ResetEffect {
        id: String,
    },
    LoadPreset {
        name: String,
    },
    SavePreset {
        name: String,
    },
    DeletePreset {
        name: String,
    },
    /// Un autre logiciel (VeeMeeter) choisit le micro : `by` est affiché dans
    /// la fenêtre. Lié à la connexion : effacé quand ce client se déconnecte.
    Manage {
        by: Option<String>,
    },
    Quit,
}

// ------------------------------------------------------------------ messages

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub description: String,
    /// Source (micro) ou sortie.
    pub capture: bool,
    /// Périphérique virtuel (VeeMeeter, autres logiciels).
    pub virtual_: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    /// Fourni avec l'application (lecture seule).
    pub builtin: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub config: crate::config::Config,
    pub devices: Vec<Device>,
    pub presets: Vec<Preset>,
    /// Micro réellement lu (le défaut du système résolu).
    pub input_resolved: Option<String>,
    pub input_online: bool,
    pub target_online: bool,
    /// Nom du nœud du micro virtuel.
    pub source_name: String,
    /// Le traitement tourne (le micro est relié).
    pub running: bool,
    pub latency_ms: f32,
    pub pipewire_version: String,
    /// Logiciel qui choisit le micro en ce moment (ex. « VeeMeeter · Mic »).
    #[serde(default)]
    pub managed_by: Option<String>,
}

/// Niveaux depuis le dernier envoi : crêtes linéaires et activité de chaque effet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Levels {
    pub input: f32,
    pub output: f32,
    pub effects: Vec<(String, f32)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "msg", rename_all = "snake_case")]
pub enum Message {
    State { state: Box<Snapshot> },
    Levels { levels: Levels },
    Error { text: String },
    Pong { tag: u64 },
}

pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn linear_to_db(v: f32) -> f32 {
    if v <= 1e-9 { -180.0 } else { 20.0 * v.log10() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_roundtrip_through_set_get() {
        let mut p = Params::default_for(EffectKind::Compressor);
        assert_eq!(p.set("ratio", 4.0), Ok(4.0));
        assert_eq!(p.get("ratio"), Some(4.0));
        // Hors bornes : ramené dans l'intervalle.
        assert_eq!(p.set("ratio", 99.0), Ok(20.0));
        assert!(p.set("nope", 1.0).is_err());
        assert!(p.set("ratio", f32::NAN).is_err());
    }

    #[test]
    fn every_spec_is_readable_and_writable() {
        for kind in EffectKind::ALL {
            let mut p = Params::default_for(kind);
            assert_eq!(p.kind(), kind);
            for s in p.specs() {
                let v = p.get(&s.name).unwrap_or_else(|| panic!("{kind:?}.{} unreadable", s.name));
                assert!(v >= s.min && v <= s.max, "{kind:?}.{} default {v} out of range", s.name);
                assert_eq!(p.set(&s.name, s.max), Ok(s.max));
            }
        }
    }

    #[test]
    fn band_params() {
        let mut p = Params::default_for(EffectKind::Equalizer);
        assert_eq!(p.set("b3.gain", 4.5), Ok(4.5));
        assert_eq!(p.get("b3.gain"), Some(4.5));
        assert_eq!(p.set("b1.freq", 5.0), Ok(20.0));
        assert_eq!(p.set("b2.kind", 2.0), Ok(2.0));
        assert_eq!(p.get("b2.kind"), Some(2.0));
        assert!(p.set("b9.gain", 1.0).is_err());
        assert!(p.set("b0.gain", 1.0).is_err());
    }

    #[test]
    fn effect_serializes_flat() {
        let e = Effect { id: "gate1".into(), enabled: true, params: Params::default_for(EffectKind::Gate) };
        let text = toml::to_string(&e).unwrap();
        assert!(text.contains("type = \"gate\""), "{text}");
        let back: Effect = toml::from_str(&text).unwrap();
        assert_eq!(back, e);
    }

    /// Contrat avec VeeMeeter (`src/engine/epe.rs` chez lui) : ne pas changer.
    #[test]
    fn manage_command_wire_format() {
        let c: Command = serde_json::from_str(r#"{"cmd":"manage","by":"VeeMeeter · Mic"}"#).unwrap();
        assert_eq!(c, Command::Manage { by: Some("VeeMeeter · Mic".into()) });
        let c: Command = serde_json::from_str(r#"{"cmd":"manage","by":null}"#).unwrap();
        assert_eq!(c, Command::Manage { by: None });
        let c: Command = serde_json::from_str(r#"{"cmd":"set_input","device":"alsa_input.usb"}"#).unwrap();
        assert_eq!(c, Command::SetInput { device: Some("alsa_input.usb".into()) });
    }

    #[test]
    fn kinds_parse() {
        assert_eq!(EffectKind::parse("rnnoise"), Some(EffectKind::Denoise));
        assert_eq!(EffectKind::parse("auto-gain"), Some(EffectKind::AutoGain));
        assert_eq!(EffectKind::parse("eq"), Some(EffectKind::Equalizer));
        assert_eq!(EffectKind::parse("Limiter"), Some(EffectKind::Limiter));
        assert_eq!(EffectKind::parse("reverb"), None);
    }
}
