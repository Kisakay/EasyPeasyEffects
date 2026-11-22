//! La chaîne d'effets temps réel. Construite (avec allocations) par le
//! thread principal, puis exécutée et mise à jour en place par le thread
//! audio sans jamais allouer.

mod denoise;
pub mod fx;

use crate::model::{Effect, EffectKind, MAX_EFFECTS, Params, chain_signature};
use denoise::Denoise;
use fx::{AutoGain, Compressor, Equalizer, Gate, Limiter, Pitch};
use std::sync::atomic::{AtomicU32, Ordering};

enum Proc {
    Denoise(Box<Denoise>),
    Gate(Gate),
    Equalizer(Box<Equalizer>),
    Compressor(Compressor),
    AutoGain(AutoGain),
    Pitch(Box<Pitch>),
    Limiter(Box<Limiter>),
}

impl Proc {
    fn new(kind: EffectKind, rate: f32) -> Proc {
        match kind {
            EffectKind::Denoise => Proc::Denoise(Box::new(Denoise::new(rate))),
            EffectKind::Gate => Proc::Gate(Gate::new(rate)),
            EffectKind::Equalizer => Proc::Equalizer(Box::new(Equalizer::new(rate))),
            EffectKind::Compressor => Proc::Compressor(Compressor::new(rate)),
            EffectKind::AutoGain => Proc::AutoGain(AutoGain::new(rate)),
            EffectKind::Pitch => Proc::Pitch(Box::new(Pitch::new())),
            EffectKind::Limiter => Proc::Limiter(Box::new(Limiter::new(rate))),
        }
    }

    fn set(&mut self, p: &Params) {
        match self {
            Proc::Denoise(d) => d.set(p),
            Proc::Gate(g) => g.set(p),
            Proc::Equalizer(e) => {
                if let Params::Equalizer { bands } = p {
                    e.set(bands)
                }
            }
            Proc::Compressor(c) => c.set(p),
            Proc::AutoGain(a) => a.set(p),
            Proc::Pitch(x) => x.set(p),
            Proc::Limiter(l) => l.set(p),
        }
    }

    fn process(&mut self, buf: &mut [f32]) {
        match self {
            Proc::Denoise(d) => d.process(buf),
            Proc::Gate(g) => g.process(buf),
            Proc::Equalizer(e) => e.process(buf),
            Proc::Compressor(c) => c.process(buf),
            Proc::AutoGain(a) => a.process(buf),
            Proc::Pitch(x) => x.process(buf),
            Proc::Limiter(l) => l.process(buf),
        }
    }

    fn activity(&self) -> f32 {
        match self {
            Proc::Denoise(d) => d.activity(),
            Proc::Gate(g) => g.activity(),
            Proc::Compressor(c) => c.activity(),
            Proc::AutoGain(a) => a.activity(),
            Proc::Limiter(l) => l.activity(),
            Proc::Equalizer(_) | Proc::Pitch(_) => 0.0,
        }
    }
}

struct Slot {
    proc: Proc,
    enabled: bool,
}

pub struct Chain {
    slots: Vec<Slot>,
    sig: Vec<(String, EffectKind)>,
}

/// Activité de chaque effet (f32 en bits), lue par le daemon pour les VU-mètres.
pub type Activity = [AtomicU32; MAX_EFFECTS];

pub fn new_activity() -> Activity {
    std::array::from_fn(|_| AtomicU32::new(0))
}

impl Chain {
    pub fn new(effects: &[Effect], rate: f32) -> Chain {
        let slots = effects
            .iter()
            .take(MAX_EFFECTS)
            .map(|e| {
                let mut proc = Proc::new(e.kind(), rate);
                proc.set(&e.params);
                Slot { proc, enabled: e.enabled }
            })
            .collect();
        Chain { slots, sig: chain_signature(&effects[..effects.len().min(MAX_EFFECTS)]) }
    }

    /// Même structure que `effects` : les réglages peuvent être copiés en place.
    pub fn same_shape(&self, effects: &[Effect]) -> bool {
        self.sig.len() == effects.len().min(MAX_EFFECTS)
            && self.sig.iter().zip(effects).all(|((id, kind), e)| *id == e.id && *kind == e.kind())
    }

    /// Recopie les réglages (thread audio : aucune allocation).
    pub fn update(&mut self, effects: &[Effect]) {
        for (slot, e) in self.slots.iter_mut().zip(effects) {
            slot.enabled = e.enabled;
            slot.proc.set(&e.params);
        }
    }

    pub fn process(&mut self, buf: &mut [f32], activity: &Activity) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.enabled {
                slot.proc.process(buf);
            }
            let a = if slot.enabled { slot.proc.activity() } else { 0.0 };
            activity[i].store(a.to_bits(), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn default_chain_runs_and_stays_finite() {
        let cfg = Config::default();
        let mut chain = Chain::new(&cfg.effects, 48_000.0);
        let activity = new_activity();
        let mut buf: Vec<f32> = (0..9600).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        chain.process(&mut buf, &activity);
        assert!(buf.iter().all(|s| s.is_finite()));
        assert!(buf.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn shape_detects_structure_changes() {
        let cfg = Config::default();
        let chain = Chain::new(&cfg.effects, 48_000.0);
        assert!(chain.same_shape(&cfg.effects));
        let mut fx = cfg.effects.clone();
        fx[0].enabled = !fx[0].enabled;
        assert!(chain.same_shape(&fx), "enabling is a setting, not a structure change");
        fx.swap(0, 1);
        assert!(!chain.same_shape(&fx));
        fx.pop();
        assert!(!chain.same_shape(&fx));
    }
}
