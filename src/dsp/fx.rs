//! Les effets, en Rust pur, sur un signal mono f32. Rien n'alloue après la
//! construction : tout tourne dans le thread temps réel de PipeWire.

use crate::model::{Band, BandKind, MAX_BANDS, Params, db_to_linear, linear_to_db};
use std::f32::consts::PI;

/// Coefficient d'un lissage exponentiel de constante de temps `ms`.
fn coef(ms: f32, rate: f32) -> f32 {
    if ms <= 0.0 { 0.0 } else { (-1.0 / (ms * 0.001 * rate)).exp() }
}

// -------------------------------------------------------------- biquad

#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// Coefficients RBJ (Audio EQ Cookbook), calculés en f64.
    pub fn design(band: &Band, rate: f32) -> Biquad {
        let f = (band.freq as f64).clamp(10.0, rate as f64 * 0.49);
        let q = (band.q as f64).max(0.05);
        let w0 = 2.0 * std::f64::consts::PI * f / rate as f64;
        let (sn, cs) = w0.sin_cos();
        let alpha = sn / (2.0 * q);
        let a = 10f64.powf(band.gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match band.kind {
            BandKind::LowCut => ((1.0 + cs) / 2.0, -(1.0 + cs), (1.0 + cs) / 2.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BandKind::HighCut => ((1.0 - cs) / 2.0, 1.0 - cs, (1.0 - cs) / 2.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BandKind::Peak => {
                (1.0 + alpha * a, -2.0 * cs, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cs, 1.0 - alpha / a)
            }
            BandKind::LowShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cs + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                    a * ((a + 1.0) - (a - 1.0) * cs - s),
                    (a + 1.0) + (a - 1.0) * cs + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                    (a + 1.0) + (a - 1.0) * cs - s,
                )
            }
            BandKind::HighShelf => {
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cs + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                    a * ((a + 1.0) + (a - 1.0) * cs - s),
                    (a + 1.0) - (a - 1.0) * cs + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cs),
                    (a + 1.0) - (a - 1.0) * cs - s,
                )
            }
        };
        Biquad {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Nouveaux coefficients, mémoire du filtre conservée (pas de clic).
    pub fn retune(&mut self, other: &Biquad) {
        let (z1, z2) = (self.z1, self.z2);
        *self = *other;
        self.z1 = z1;
        self.z2 = z2;
    }

    #[inline]
    pub fn run(&mut self, x: f32) -> f32 {
        // Forme directe II transposée.
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    /// Réponse en amplitude (linéaire) à la fréquence `f`.
    pub fn magnitude(&self, f: f32, rate: f32) -> f32 {
        let w = 2.0 * PI * f / rate;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

// ----------------------------------------------------------- égaliseur

pub struct Equalizer {
    rate: f32,
    filters: [Biquad; MAX_BANDS],
    bands: [Option<Band>; MAX_BANDS],
    count: usize,
}

impl Equalizer {
    pub fn new(rate: f32) -> Equalizer {
        Equalizer { rate, filters: [Biquad::default(); MAX_BANDS], bands: [None; MAX_BANDS], count: 0 }
    }

    pub fn set(&mut self, bands: &[Band]) {
        self.count = bands.len().min(MAX_BANDS);
        for (i, b) in bands.iter().take(MAX_BANDS).enumerate() {
            if self.bands[i] != Some(*b) {
                let fresh = Biquad::design(b, self.rate);
                if self.bands[i].is_some_and(|old| old.kind == b.kind) {
                    self.filters[i].retune(&fresh);
                } else {
                    self.filters[i] = fresh;
                }
                self.bands[i] = Some(*b);
            }
        }
        for slot in &mut self.bands[self.count..] {
            *slot = None;
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for f in &mut self.filters[..self.count] {
            for s in buf.iter_mut() {
                *s = f.run(*s);
            }
        }
    }
}

// ---------------------------------------------------------------- porte

pub struct Gate {
    rate: f32,
    threshold: f32,
    close_below: f32,
    floor: f32,
    attack: f32,
    release: f32,
    hold: usize,
    env: f32,
    env_rel: f32,
    gain: f32,
    open: bool,
    held: usize,
}

impl Gate {
    pub fn new(rate: f32) -> Gate {
        Gate {
            rate,
            threshold: 0.0,
            close_below: 0.0,
            floor: 0.0,
            attack: 0.0,
            release: 0.0,
            hold: 0,
            env: 0.0,
            env_rel: coef(10.0, rate),
            gain: 1.0,
            open: false,
            held: 0,
        }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::Gate { threshold_db, range_db, attack_ms, hold_ms, release_ms } = *p else { return };
        self.threshold = db_to_linear(threshold_db);
        // Hystérésis de 3 dB : la porte ne bat pas autour du seuil.
        self.close_below = db_to_linear(threshold_db - 3.0);
        self.floor = if range_db <= -89.0 { 0.0 } else { db_to_linear(range_db) };
        self.attack = coef(attack_ms, self.rate);
        self.release = coef(release_ms, self.rate);
        self.hold = (hold_ms * 0.001 * self.rate) as usize;
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            let x = s.abs();
            self.env = if x > self.env { x } else { self.env * self.env_rel };
            if self.env >= self.threshold {
                self.open = true;
                self.held = self.hold;
            } else if self.env < self.close_below {
                if self.held > 0 {
                    self.held -= 1;
                } else {
                    self.open = false;
                }
            }
            let target = if self.open { 1.0 } else { self.floor };
            let k = if target > self.gain { self.attack } else { self.release };
            self.gain = target + (self.gain - target) * k;
            *s *= self.gain;
        }
    }

    /// Réduction actuelle (dB, positive).
    pub fn activity(&self) -> f32 {
        -linear_to_db(self.gain).max(-90.0)
    }
}

// ----------------------------------------------------------- compresseur

pub struct Compressor {
    rate: f32,
    threshold: f32,
    ratio: f32,
    knee: f32,
    attack: f32,
    release: f32,
    makeup: f32,
    /// Gain calculé lissé (dB, ≤ 0).
    gr: f32,
}

impl Compressor {
    pub fn new(rate: f32) -> Compressor {
        Compressor { rate, threshold: -20.0, ratio: 3.0, knee: 6.0, attack: 0.0, release: 0.0, makeup: 0.0, gr: 0.0 }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::Compressor { threshold_db, ratio, knee_db, attack_ms, release_ms, makeup_db } = *p else {
            return;
        };
        self.threshold = threshold_db;
        self.ratio = ratio.max(1.0);
        self.knee = knee_db.max(0.0);
        self.attack = coef(attack_ms, self.rate);
        self.release = coef(release_ms, self.rate);
        self.makeup = makeup_db;
    }

    /// Courbe statique (dB → dB), genou doux.
    pub fn curve(&self, x: f32) -> f32 {
        let over = x - self.threshold;
        if 2.0 * over < -self.knee {
            x
        } else if self.knee > 0.0 && 2.0 * over.abs() <= self.knee {
            let t = over + self.knee / 2.0;
            x + (1.0 / self.ratio - 1.0) * t * t / (2.0 * self.knee)
        } else {
            self.threshold + over / self.ratio
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            let x = linear_to_db(s.abs()).max(-120.0);
            let target = self.curve(x) - x;
            let k = if target < self.gr { self.attack } else { self.release };
            self.gr = target + (self.gr - target) * k;
            *s *= db_to_linear(self.gr + self.makeup);
        }
    }

    pub fn activity(&self) -> f32 {
        -self.gr
    }
}

// ------------------------------------------------------------- auto gain

pub struct AutoGain {
    rate: f32,
    target: f32,
    max_gain: f32,
    silence: f32,
    speed: f32,
    rms_coef: f32,
    power: f32,
    /// Gain visé courant (dB) et gain appliqué (linéaire, lissé).
    gain_db: f32,
    gain: f32,
    smooth: f32,
}

impl AutoGain {
    pub fn new(rate: f32) -> AutoGain {
        AutoGain {
            rate,
            target: -20.0,
            max_gain: 18.0,
            silence: -50.0,
            speed: 0.0,
            rms_coef: coef(300.0, rate),
            power: 0.0,
            gain_db: 0.0,
            gain: 1.0,
            smooth: coef(20.0, rate),
        }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::AutoGain { target_db, max_gain_db, speed_s, silence_db } = *p else { return };
        self.target = target_db;
        self.max_gain = max_gain_db;
        self.silence = silence_db;
        self.speed = 1.0 - coef(speed_s * 1000.0, self.rate);
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            let x2 = *s * *s;
            self.power = x2 + (self.power - x2) * self.rms_coef;
            let level = 10.0 * self.power.max(1e-12).log10();
            if level > self.silence {
                let want = (self.target - level).clamp(-12.0, self.max_gain);
                self.gain_db += (want - self.gain_db) * self.speed;
            }
            let g = db_to_linear(self.gain_db);
            self.gain = g + (self.gain - g) * self.smooth;
            *s *= self.gain;
        }
    }

    pub fn activity(&self) -> f32 {
        linear_to_db(self.gain)
    }
}

// --------------------------------------------------------------- limiteur

/// Anticipation du limiteur (~1,3 ms à 48 kHz).
const LOOKAHEAD: usize = 64;

pub struct Limiter {
    rate: f32,
    ceiling: f32,
    release: f32,
    attack: f32,
    delay: [f32; LOOKAHEAD],
    pos: usize,
    gain: f32,
}

impl Limiter {
    pub fn new(rate: f32) -> Limiter {
        Limiter {
            rate,
            ceiling: db_to_linear(-1.0),
            release: 0.0,
            attack: coef(LOOKAHEAD as f32 / rate * 1000.0 / 4.0, rate),
            delay: [0.0; LOOKAHEAD],
            pos: 0,
            gain: 1.0,
        }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::Limiter { ceiling_db, release_ms } = *p else { return };
        self.ceiling = db_to_linear(ceiling_db);
        self.release = coef(release_ms, self.rate);
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            let x = *s;
            let peak = x.abs();
            let target = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
            let k = if target < self.gain { self.attack } else { self.release };
            self.gain = target + (self.gain - target) * k;
            let out = self.delay[self.pos] * self.gain;
            self.delay[self.pos] = x;
            self.pos = (self.pos + 1) % LOOKAHEAD;
            // Filet de sécurité : jamais au-dessus du plafond.
            *s = out.clamp(-self.ceiling, self.ceiling);
        }
    }

    pub fn activity(&self) -> f32 {
        -linear_to_db(self.gain)
    }
}

// ----------------------------------------------------------------- pitch

const PITCH_BUF: usize = 8192;
/// Fenêtre des deux têtes de lecture (~43 ms) : bon compromis pour la voix.
const PITCH_WIN: f32 = 2048.0;

/// Décaleur de hauteur à lignes à retard : deux têtes de lecture qui défilent
/// à une autre vitesse que l'écriture, en fondu enchaîné.
pub struct Pitch {
    buf: Box<[f32; PITCH_BUF]>,
    write: usize,
    phase: f32,
    step: f32,
    active: bool,
}

impl Pitch {
    pub fn new() -> Pitch {
        Pitch { buf: Box::new([0.0; PITCH_BUF]), write: 0, phase: 0.0, step: 0.0, active: false }
    }

    pub fn set(&mut self, p: &Params) {
        let Params::Pitch { semitones } = *p else { return };
        let ratio = 2f32.powf(semitones / 12.0);
        self.step = (1.0 - ratio) / PITCH_WIN;
        self.active = semitones.abs() > 0.01;
    }

    fn tap(&self, delay: f32) -> f32 {
        let pos = (self.write as f32 - delay - 1.0).rem_euclid(PITCH_BUF as f32);
        let i = pos as usize;
        let frac = pos - i as f32;
        let a = self.buf[i % PITCH_BUF];
        let b = self.buf[(i + 1) % PITCH_BUF];
        a + (b - a) * frac
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            self.buf[self.write] = *s;
            if self.active {
                let p1 = self.phase;
                let p2 = (self.phase + 0.5).fract();
                // sin² : les deux fenêtres décalées d'une demi-période somment à 1.
                let w1 = (PI * p1).sin().powi(2);
                let w2 = (PI * p2).sin().powi(2);
                *s = self.tap(p1 * PITCH_WIN) * w1 + self.tap(p2 * PITCH_WIN) * w2;
                self.phase = (self.phase + self.step).rem_euclid(1.0);
            }
            self.write = (self.write + 1) % PITCH_BUF;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EffectKind;

    const R: f32 = 48_000.0;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (2.0 * PI * freq * i as f32 / R).sin()).collect()
    }

    fn peak(buf: &[f32]) -> f32 {
        buf.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    #[test]
    fn peak_filter_boosts_its_frequency() {
        let b = Band { kind: BandKind::Peak, freq: 1000.0, gain_db: 6.0, q: 1.0 };
        let f = Biquad::design(&b, R);
        assert!((linear_to_db(f.magnitude(1000.0, R)) - 6.0).abs() < 0.05);
        assert!(linear_to_db(f.magnitude(50.0, R)).abs() < 0.2);
    }

    #[test]
    fn low_cut_removes_rumble() {
        let b = Band { kind: BandKind::LowCut, freq: 100.0, gain_db: 0.0, q: 0.71 };
        let f = Biquad::design(&b, R);
        assert!(linear_to_db(f.magnitude(20.0, R)) < -20.0);
        assert!(linear_to_db(f.magnitude(1000.0, R)).abs() < 0.1);
    }

    #[test]
    fn shelves_reach_their_gain() {
        let lo = Biquad::design(&Band { kind: BandKind::LowShelf, freq: 200.0, gain_db: 4.0, q: 0.71 }, R);
        assert!((linear_to_db(lo.magnitude(20.0, R)) - 4.0).abs() < 0.2);
        let hi = Biquad::design(&Band { kind: BandKind::HighShelf, freq: 4000.0, gain_db: -5.0, q: 0.71 }, R);
        assert!((linear_to_db(hi.magnitude(20_000.0, R)) + 5.0).abs() < 0.3);
    }

    #[test]
    fn gate_closes_on_silence_and_opens_on_voice() {
        let mut g = Gate::new(R);
        g.set(&Params::default_for(EffectKind::Gate));
        let mut quiet = sine(300.0, db_to_linear(-60.0), 48_000);
        g.process(&mut quiet);
        assert!(g.activity() > 25.0, "gate should be closed, reduction {}", g.activity());
        let mut loud = sine(300.0, db_to_linear(-20.0), 4_800);
        g.process(&mut loud);
        assert!(g.activity() < 1.0, "gate should be open, reduction {}", g.activity());
    }

    #[test]
    fn compressor_follows_its_curve() {
        let mut c = Compressor::new(R);
        c.set(&Params::Compressor {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            makeup_db: 0.0,
        });
        assert_eq!(c.curve(-30.0), -30.0);
        assert!((c.curve(0.0) - -15.0).abs() < 1e-4);
        // Un signal continu : la réduction rejoint la courbe (-4 dB → -16 + 4 = 12 dB de réduction).
        let mut buf = vec![db_to_linear(-4.0); 24_000];
        c.process(&mut buf);
        assert!((c.activity() - 12.0).abs() < 0.2, "reduction {}", c.activity());
    }

    #[test]
    fn autogain_brings_a_quiet_voice_up() {
        let mut a = AutoGain::new(R);
        a.set(&Params::AutoGain { target_db: -20.0, max_gain_db: 18.0, speed_s: 0.5, silence_db: -60.0 });
        let mut buf = sine(300.0, db_to_linear(-30.0), 48_000 * 4);
        a.process(&mut buf);
        let tail = &buf[buf.len() - 4800..];
        let rms = (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt();
        // L'AGC mesure son entrée : il converge vers « cible − niveau d'entrée ».
        assert!((linear_to_db(rms) - -20.0).abs() < 1.5, "rms {}", linear_to_db(rms));
    }

    #[test]
    fn autogain_holds_during_silence() {
        let mut a = AutoGain::new(R);
        a.set(&Params::default_for(EffectKind::AutoGain));
        let mut silence = vec![0.0; 48_000];
        a.process(&mut silence);
        assert!(a.activity().abs() < 0.01);
    }

    #[test]
    fn limiter_never_exceeds_ceiling() {
        let mut l = Limiter::new(R);
        l.set(&Params::Limiter { ceiling_db: -3.0, release_ms: 50.0 });
        let mut buf = sine(440.0, 2.0, 9_600);
        l.process(&mut buf);
        assert!(peak(&buf) <= db_to_linear(-3.0) + 1e-6);
        // Signal sous le plafond : intact (au retard près).
        let mut l = Limiter::new(R);
        l.set(&Params::Limiter { ceiling_db: -1.0, release_ms: 50.0 });
        let input = sine(440.0, 0.3, 4_800);
        let mut buf = input.clone();
        l.process(&mut buf);
        assert!((buf[LOOKAHEAD + 1000] - input[1000]).abs() < 1e-4);
    }

    #[test]
    fn pitch_up_raises_the_frequency() {
        let mut p = Pitch::new();
        p.set(&Params::Pitch { semitones: 12.0 });
        let mut buf = sine(200.0, 0.5, 48_000);
        p.process(&mut buf);
        let tail = &buf[24_000..];
        let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        // 0,5 s : 100 cycles à 200 Hz, ~200 une octave au-dessus.
        assert!((170..=230).contains(&crossings), "{crossings} rising crossings");
    }

    #[test]
    fn pitch_zero_is_transparent() {
        let mut p = Pitch::new();
        p.set(&Params::Pitch { semitones: 0.0 });
        let input = sine(300.0, 0.5, 1_000);
        let mut buf = input.clone();
        p.process(&mut buf);
        assert_eq!(buf, input);
    }

    #[test]
    fn equalizer_retunes_without_reset() {
        let mut eq = Equalizer::new(R);
        let Params::Equalizer { mut bands } = Params::default_for(EffectKind::Equalizer) else { unreachable!() };
        eq.set(&bands);
        let mut buf = sine(1000.0, 0.5, 4800);
        eq.process(&mut buf);
        bands[2].gain_db = 6.0;
        eq.set(&bands);
        let mut buf = sine(1000.0, 0.5, 9600);
        eq.process(&mut buf);
        let p = peak(&buf[4800..]);
        assert!((linear_to_db(p / 0.5) - 6.0).abs() < 0.5, "{}", linear_to_db(p / 0.5));
    }
}
