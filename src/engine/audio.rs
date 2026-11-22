//! Le chemin audio : un flux de capture (relié au micro choisi par le moteur,
//! jamais par le gestionnaire de session) qui traite le son, et un flux de
//! sortie de classe `Audio/Source` : le micro virtuel que les applications
//! enregistrent. Entre les deux, un tampon circulaire.
//!
//! Les deux callbacks `process` tournent dans le thread temps réel de
//! PipeWire : ils n'allouent jamais et ne prennent les verrous qu'en
//! `try_lock` (en cas de conflit, la mise à jour attend le cycle suivant).

use crate::dsp::{self, Activity, Chain};
use crate::model::{Effect, RATE, db_to_linear};
use pipewire::{self as pw, properties::properties, spa};
use spa::pod::{Object, Value, serialize::PodSerializer};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub const CAPTURE_NAME: &str = "easypeasyeffects.capture";
pub const SOURCE_NAME: &str = "easypeasyeffects.mic";
/// Les deux flux partagent le même pilote : ils avancent au même rythme.
const GROUP: &str = "easypeasyeffects";
/// Plus grand cycle traité d'un bloc (au-delà, le reste est coupé).
const MAX_FRAMES: usize = 8192;
/// Capacité du tampon entre capture et sortie (~340 ms).
const RING: usize = 16_384;
/// Marge gardée en plus d'un cycle de sortie (20 ms) : au-delà, le plus
/// ancien est jeté pour que la latence ne dérive jamais.
const MARGIN: usize = 960;
/// Canaux du micro virtuel (le traitement est mono, dupliqué).
pub const SOURCE_CHANNELS: [&str; 2] = ["FL", "FR"];

/// Réglages en attente, posés par le thread principal.
pub struct Pending {
    pub version: u64,
    pub effects: Vec<Effect>,
    pub bypass: bool,
    pub input_gain: f32,
    pub output_gain: f32,
    /// Nouvelle chaîne quand sa structure a changé (construite hors temps réel).
    pub chain: Option<Box<Chain>>,
    /// Ancienne chaîne rendue par le thread audio, libérée par le thread principal.
    pub garbage: Option<Box<Chain>>,
}

/// Tampon circulaire mono de taille fixe.
pub struct Ring {
    buf: Box<[f32]>,
    read: usize,
    len: usize,
}

impl Ring {
    fn new() -> Ring {
        Ring { buf: vec![0.0; RING].into_boxed_slice(), read: 0, len: 0 }
    }

    fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            if self.len == RING {
                // Plein : le plus ancien laisse sa place.
                self.read = (self.read + 1) % RING;
                self.len -= 1;
            }
            self.buf[(self.read + self.len) % RING] = s;
            self.len += 1;
        }
    }

    fn drop_oldest(&mut self, n: usize) {
        let n = n.min(self.len);
        self.read = (self.read + n) % RING;
        self.len -= n;
    }

    fn pop(&mut self) -> Option<f32> {
        if self.len == 0 {
            return None;
        }
        let s = self.buf[self.read];
        self.read = (self.read + 1) % RING;
        self.len -= 1;
        Some(s)
    }
}

/// État partagé entre le thread principal et le thread audio.
pub struct Shared {
    pub pending: Mutex<Pending>,
    pub ring: Mutex<Ring>,
    pub input_peak: AtomicU32,
    pub output_peak: AtomicU32,
    pub activity: Activity,
    /// Échantillons en attente dans le tampon au dernier cycle de sortie.
    pub buffered: AtomicU32,
    /// Taille du dernier cycle de capture.
    pub quantum: AtomicU32,
}

impl Shared {
    pub fn new(effects: &[Effect]) -> Arc<Shared> {
        Arc::new(Shared {
            pending: Mutex::new(Pending {
                version: 0,
                effects: effects.to_vec(),
                bypass: false,
                input_gain: 1.0,
                output_gain: 1.0,
                chain: None,
                garbage: None,
            }),
            ring: Mutex::new(Ring::new()),
            input_peak: AtomicU32::new(0),
            output_peak: AtomicU32::new(0),
            activity: dsp::new_activity(),
            buffered: AtomicU32::new(0),
            quantum: AtomicU32::new(0),
        })
    }

    /// Crêtes depuis le dernier appel (remises à zéro).
    pub fn take_peaks(&self) -> (f32, f32) {
        (
            f32::from_bits(self.input_peak.swap(0, Ordering::Relaxed)),
            f32::from_bits(self.output_peak.swap(0, Ordering::Relaxed)),
        )
    }

    pub fn activity(&self, i: usize) -> f32 {
        self.activity.get(i).map_or(0.0, |a| f32::from_bits(a.load(Ordering::Relaxed)))
    }

    /// Latence ajoutée estimée (ms) : tampon + cycle.
    pub fn latency_ms(&self) -> f32 {
        let samples = self.buffered.load(Ordering::Relaxed) + self.quantum.load(Ordering::Relaxed);
        samples as f32 * 1000.0 / RATE as f32
    }
}

fn peak_max(slot: &AtomicU32, buf: &[f32]) {
    let p = buf.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if p.is_finite() {
        // f32 positifs : l'ordre des bits suit l'ordre des valeurs.
        slot.fetch_max(p.to_bits(), Ordering::Relaxed);
    }
}

/// État propre au thread audio (le flux de capture).
struct CaptureRt {
    shared: Arc<Shared>,
    chain: Box<Chain>,
    version: u64,
    bypass: bool,
    input_gain: f32,
    output_gain: f32,
    channels: usize,
    scratch: Box<[f32]>,
}

impl CaptureRt {
    fn sync(&mut self) {
        let Ok(mut p) = self.shared.pending.try_lock() else { return };
        if p.version == self.version {
            return;
        }
        if let Some(fresh) = p.chain.take() {
            let old = std::mem::replace(&mut self.chain, fresh);
            p.garbage = Some(old);
        }
        if self.chain.same_shape(&p.effects) {
            self.chain.update(&p.effects);
        }
        self.bypass = p.bypass;
        self.input_gain = p.input_gain;
        self.output_gain = p.output_gain;
        self.version = p.version;
    }

    fn process(&mut self, stream: &pw::stream::Stream) {
        self.sync();
        let frames = {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
            let Some(bytes) = data.data() else { return };
            let Some(bytes) = bytes.get(offset..offset + size) else { return };
            let ch = self.channels.max(1);
            let frames = (bytes.len() / 4 / ch).min(MAX_FRAMES);
            // Canaux du micro moyennés en mono (pas de +6 dB sur un micro dupliqué).
            let samples = bytes.as_chunks::<4>().0;
            let scale = self.input_gain / ch as f32;
            for (f, out) in self.scratch[..frames].iter_mut().enumerate() {
                let sum: f32 = (0..ch).map(|c| f32::from_le_bytes(samples[f * ch + c])).sum();
                *out = if sum.is_finite() { sum * scale } else { 0.0 };
            }
            frames
        };
        self.shared.quantum.store(frames as u32, Ordering::Relaxed);
        let buf = &mut self.scratch[..frames];
        peak_max(&self.shared.input_peak, buf);
        if !self.bypass {
            self.chain.process(buf, &self.shared.activity);
            if self.output_gain != 1.0 {
                for s in buf.iter_mut() {
                    *s *= self.output_gain;
                }
            }
        }
        peak_max(&self.shared.output_peak, buf);
        if let Ok(mut ring) = self.shared.ring.try_lock() {
            ring.push(buf);
        }
    }
}

struct SourceRt {
    shared: Arc<Shared>,
}

impl SourceRt {
    fn process(&mut self, stream: &pw::stream::Stream) {
        let Some(mut buffer) = stream.dequeue_buffer() else { return };
        let requested = buffer.requested() as usize;
        let Some(data) = buffer.datas_mut().first_mut() else { return };
        let ch = SOURCE_CHANNELS.len();
        let stride = 4 * ch;
        let written = {
            let Some(bytes) = data.data() else { return };
            let room = bytes.len() / stride;
            let frames = if requested > 0 { requested.min(room) } else { room.min(1024) };
            let mut ring = self.shared.ring.try_lock().ok();
            if let Some(r) = ring.as_mut() {
                if r.len > frames + MARGIN {
                    let extra = r.len - frames - MARGIN;
                    r.drop_oldest(extra);
                }
                self.shared.buffered.store(r.len.saturating_sub(frames) as u32, Ordering::Relaxed);
            }
            for f in 0..frames {
                let s = ring.as_mut().and_then(|r| r.pop()).unwrap_or(0.0);
                let le = s.to_le_bytes();
                for c in 0..ch {
                    let at = f * stride + c * 4;
                    bytes[at..at + 4].copy_from_slice(&le);
                }
            }
            frames
        };
        let chunk = data.chunk_mut();
        *chunk.offset_mut() = 0;
        *chunk.stride_mut() = stride as i32;
        *chunk.size_mut() = (written * stride) as u32;
    }
}

/// Format F32 entrelacé à 48 kHz ; PipeWire convertit le reste.
fn format(channels: &[&str]) -> Vec<u8> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels.len() as u32);
    let mut pos = [0u32; spa::sys::SPA_AUDIO_MAX_CHANNELS as usize];
    for (slot, ch) in pos.iter_mut().zip(channels) {
        *slot = channel_id(ch);
    }
    info.set_position(pos);
    let value = Value::Object(Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &value).expect("pod serializes").0.into_inner()
}

fn channel_id(name: &str) -> u32 {
    use spa::sys::*;
    match name {
        "MONO" => SPA_AUDIO_CHANNEL_MONO,
        "FL" => SPA_AUDIO_CHANNEL_FL,
        "FR" => SPA_AUDIO_CHANNEL_FR,
        _ => SPA_AUDIO_CHANNEL_UNKNOWN,
    }
}

/// Le chemin audio vivant. Le relâcher détruit les deux nœuds.
pub struct Path {
    _capture_listener: pw::stream::StreamListener<CaptureRt>,
    _capture: pw::stream::StreamRc,
    _source_listener: pw::stream::StreamListener<SourceRt>,
    _source: pw::stream::StreamRc,
    /// Canaux lus sur le micro (1 ou 2).
    pub channels: usize,
    pub name: String,
}

impl Path {
    /// `channels` : 1 (mono) ou 2 (stéréo, moyennés). `name` : nom du micro virtuel.
    pub fn new(
        core: &pw::core::CoreRc,
        shared: Arc<Shared>,
        effects: &[Effect],
        channels: usize,
        name: &str,
        on_state: impl Fn(bool) + 'static,
    ) -> Result<Path, pw::Error> {
        let channels = channels.clamp(1, 2);
        let capture = pw::stream::StreamRc::new(
            core.clone(),
            CAPTURE_NAME,
            properties! {
                "media.type" => "Audio",
                "media.category" => "Capture",
                "media.role" => "Communication",
                "media.name" => "EasyPeasyEffects microphone input",
                "node.name" => CAPTURE_NAME,
                "node.description" => "EasyPeasyEffects (input)",
                // Le moteur relie lui-même le micro choisi : jamais WirePlumber.
                "node.autoconnect" => "false",
                "node.dont-reconnect" => "true",
                "node.group" => GROUP,
                "stream.dont-remix" => "true",
                "application.name" => "EasyPeasyEffects",
                "application.id" => "easypeasyeffects",
                "application.icon-name" => "easypeasyeffects",
            },
        )?;
        let rt = CaptureRt {
            shared: shared.clone(),
            chain: Box::new(Chain::new(effects, RATE as f32)),
            version: u64::MAX,
            bypass: false,
            input_gain: 1.0,
            output_gain: 1.0,
            channels,
            scratch: vec![0.0; MAX_FRAMES].into_boxed_slice(),
        };
        let capture_listener = capture
            .add_local_listener_with_user_data(rt)
            .state_changed(move |_s, _rt, _old, new| on_state(matches!(new, pw::stream::StreamState::Streaming)))
            .process(|stream, rt| rt.process(stream))
            .register()?;
        let layout: &[&str] = if channels == 1 { &["MONO"] } else { &["FL", "FR"] };
        let fmt = format(layout);
        let mut params = [spa::pod::Pod::from_bytes(&fmt).expect("valid pod")];
        capture.connect(
            spa::utils::Direction::Input,
            None,
            pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )?;

        let source = pw::stream::StreamRc::new(
            core.clone(),
            SOURCE_NAME,
            properties! {
                "media.type" => "Audio",
                // Un vrai micro aux yeux des applications (et de VeeMeeter).
                "media.class" => "Audio/Source",
                "node.name" => SOURCE_NAME,
                "node.description" => name,
                "node.nick" => name,
                "media.name" => name,
                "device.icon-name" => "audio-input-microphone",
                "node.autoconnect" => "false",
                "node.group" => GROUP,
                "application.name" => "EasyPeasyEffects",
                "application.id" => "easypeasyeffects",
            },
        )?;
        let source_listener = source
            .add_local_listener_with_user_data(SourceRt { shared })
            .process(|stream, rt| rt.process(stream))
            .register()?;
        let fmt = format(&SOURCE_CHANNELS);
        let mut params = [spa::pod::Pod::from_bytes(&fmt).expect("valid pod")];
        source.connect(
            spa::utils::Direction::Output,
            None,
            pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
            &mut params,
        )?;
        Ok(Path {
            _capture_listener: capture_listener,
            _capture: capture,
            _source_listener: source_listener,
            _source: source,
            channels,
            name: name.to_string(),
        })
    }
}

/// Pose de nouveaux réglages ; la chaîne est reconstruite si sa structure a changé.
pub fn push_settings(shared: &Shared, effects: &[Effect], bypass: bool, input_db: f32, output_db: f32, rebuild: bool) {
    let fresh = rebuild.then(|| Box::new(Chain::new(effects, RATE as f32)));
    let mut p = shared.pending.lock().unwrap();
    // Libérée ici, hors du thread audio.
    p.garbage = None;
    if fresh.is_some() {
        p.chain = fresh;
    }
    p.effects = effects.to_vec();
    p.bypass = bypass;
    p.input_gain = db_to_linear(input_db);
    p.output_gain = db_to_linear(output_db);
    p.version = p.version.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_order_and_drops_oldest_when_full() {
        let mut r = Ring::new();
        r.push(&[1.0, 2.0, 3.0]);
        assert_eq!(r.pop(), Some(1.0));
        r.drop_oldest(1);
        assert_eq!(r.pop(), Some(3.0));
        assert_eq!(r.pop(), None);
        let many: Vec<f32> = (0..RING + 10).map(|i| i as f32).collect();
        r.push(&many);
        assert_eq!(r.len, RING);
        assert_eq!(r.pop(), Some(10.0));
    }

    #[test]
    fn format_pod_is_valid() {
        let bytes = format(&["MONO"]);
        assert!(spa::pod::Pod::from_bytes(&bytes).is_some());
    }
}
