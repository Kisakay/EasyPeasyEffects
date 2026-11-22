//! Suppression de bruit RNNoise (nnnoiseless, Rust pur) : trames de 480
//! échantillons à 48 kHz, soit 10 ms de latence ajoutée.

use crate::model::Params;
use nnnoiseless::DenoiseState;

const FRAME: usize = DenoiseState::FRAME_SIZE;
/// nnnoiseless attend des échantillons à l'échelle 16 bits.
const SCALE: f32 = 32768.0;

pub struct Denoise {
    state: Box<DenoiseState<'static>>,
    input: [f32; FRAME],
    /// Trame traitée en cours de lecture, et la même non traitée (mélange).
    wet: [f32; FRAME],
    dry: [f32; FRAME],
    pos: usize,
    mix: f32,
    vad_threshold: f32,
    vad: f32,
    /// Coupure par détection de voix : gain lissé et maintien (en trames).
    gate: f32,
    hold: u32,
    open_coef: f32,
    close_coef: f32,
}

impl Denoise {
    pub fn new(rate: f32) -> Denoise {
        let ms = |ms: f32| (-1.0 / (ms * 0.001 * rate)).exp();
        Denoise {
            state: DenoiseState::new(),
            input: [0.0; FRAME],
            wet: [0.0; FRAME],
            dry: [0.0; FRAME],
            pos: 0,
            mix: 1.0,
            vad_threshold: 0.0,
            vad: 0.0,
            gate: 1.0,
            hold: 0,
            open_coef: ms(5.0),
            close_coef: ms(80.0),
        }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::Denoise { mix, vad_threshold } = *p else { return };
        self.mix = mix.clamp(0.0, 1.0);
        self.vad_threshold = vad_threshold.clamp(0.0, 1.0);
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            let i = self.pos;
            let out = self.wet[i] * self.mix + self.dry[i] * (1.0 - self.mix);
            self.input[i] = *s;
            let target = if self.vad_threshold <= 0.0 || self.hold > 0 { 1.0 } else { 0.0 };
            let k = if target > self.gate { self.open_coef } else { self.close_coef };
            self.gate = target + (self.gate - target) * k;
            *s = out * self.gate;
            self.pos += 1;
            if self.pos == FRAME {
                self.pos = 0;
                self.frame();
            }
        }
    }

    fn frame(&mut self) {
        let mut scaled = [0.0f32; FRAME];
        for (d, s) in scaled.iter_mut().zip(&self.input) {
            *d = s * SCALE;
        }
        let mut out = [0.0f32; FRAME];
        self.vad = self.state.process_frame(&mut out, &scaled);
        for (w, o) in self.wet.iter_mut().zip(&out) {
            *w = o / SCALE;
        }
        self.dry = self.input;
        // Maintien de 20 trames (200 ms) après la dernière voix détectée.
        if self.vad >= self.vad_threshold {
            self.hold = 20;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
    }

    /// Probabilité de voix de la dernière trame.
    pub fn activity(&self) -> f32 {
        self.vad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(buf: &[f32]) -> f32 {
        (buf.iter().map(|s| s * s).sum::<f32>() / buf.len() as f32).sqrt()
    }

    #[test]
    fn white_noise_is_attenuated() {
        let mut d = Denoise::new(48_000.0);
        d.set(&Params::Denoise { mix: 1.0, vad_threshold: 0.0 });
        // Bruit de fond modéré (~-37 dBFS), pseudo-aléatoire reproductible (LCG).
        let mut seed = 12345u32;
        let mut buf: Vec<f32> = (0..96_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.05
            })
            .collect();
        let before = rms(&buf[48_000..]);
        d.process(&mut buf);
        let after = rms(&buf[48_000..]);
        assert!(after < before * 0.5, "noise {before} -> {after}");
    }

    #[test]
    fn latency_is_one_frame() {
        let mut d = Denoise::new(48_000.0);
        d.set(&Params::Denoise { mix: 0.0, vad_threshold: 0.0 });
        let mut buf = vec![0.0; FRAME * 3];
        buf[10] = 1.0;
        d.process(&mut buf);
        assert_eq!(buf.iter().position(|s| *s != 0.0), Some(FRAME + 10));
    }
}
