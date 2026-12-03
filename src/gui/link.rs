//! Lien avec le daemon (aucun toolkit ici) : état partagé, thread de
//! connexion qui relance le daemon au besoin, et balistique des VU-mètres.

use crate::ipc::{self, Client};
use crate::model::{Command, Levels, Message, Snapshot};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Échelle des VU-mètres (dBFS).
pub const METER_FLOOR: f32 = -60.0;
pub const METER_TOP: f32 = 6.0;

#[derive(Default)]
pub struct Shared {
    pub sender: Option<ipc::Sender>,
    pub state: Option<Snapshot>,
    pub levels: Levels,
    pub levels_at: Option<Instant>,
    pub error: Option<(String, Instant)>,
    pub connected: bool,
    pub status: String,
}

impl Shared {
    pub fn new() -> Arc<Mutex<Shared>> {
        Arc::new(Mutex::new(Shared { status: "connecting…".into(), ..Default::default() }))
    }

    /// Envoie une commande au daemon ; la connexion perdue est oubliée.
    pub fn send(&mut self, cmd: &Command) {
        if let Some(tx) = self.sender.as_mut()
            && tx.send(cmd).is_err()
        {
            self.sender = None;
        }
    }
}

/// Thread de connexion : se (re)connecte au daemon, le démarre au besoin et
/// range chaque message dans l'état partagé.
pub fn start_connection(shared: Arc<Mutex<Shared>>, spawn: bool) {
    std::thread::Builder::new()
        .name("daemon-link".into())
        .spawn(move || {
            let mut spawned_at: Option<Instant> = None;
            loop {
                match Client::connect() {
                    Ok(mut client) => {
                        if client.send(&Command::Subscribe { meters: true }).is_err() {
                            continue;
                        }
                        let (sender, rx) = client.split();
                        {
                            let mut s = shared.lock().unwrap();
                            s.sender = Some(sender);
                            s.connected = true;
                            s.status = "connected".into();
                        }
                        for msg in rx {
                            let mut s = shared.lock().unwrap();
                            match msg {
                                Ok(Message::State { state }) => s.state = Some(*state),
                                Ok(Message::Levels { levels }) => {
                                    s.levels = levels;
                                    s.levels_at = Some(Instant::now());
                                }
                                Ok(Message::Error { text }) => s.error = Some((text, Instant::now())),
                                Ok(Message::Pong { .. }) => {}
                                Err(_) => break,
                            }
                        }
                        let mut s = shared.lock().unwrap();
                        s.sender = None;
                        s.connected = false;
                        s.status = "engine stopped — reconnecting…".into();
                    }
                    Err(_) => {
                        let due = spawned_at.is_none_or(|t| t.elapsed() > Duration::from_secs(10));
                        if spawn && due {
                            spawned_at = Some(Instant::now());
                            let msg = match spawn_daemon() {
                                Ok(()) => "starting the engine…".to_string(),
                                Err(e) => format!("cannot start the engine: {e}"),
                            };
                            shared.lock().unwrap().status = msg;
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        })
        .expect("spawn connection thread");
}

/// Lance le daemon s'il ne tourne pas : le service systemd s'il est
/// installé, sinon `easypeasyeffects daemon` détaché. Il survit à la
/// fenêtre : le micro virtuel reste propre quand on la ferme.
fn spawn_daemon() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command as Proc, Stdio};
    let systemd = Proc::new("systemctl")
        .args(["--user", "start", "easypeasyeffects.service"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if matches!(systemd, Ok(s) if s.success()) {
        return Ok(());
    }
    Proc::new(std::env::current_exe()?)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
}

/// Amplitude crête → position 0..1 sur l'échelle du VU-mètre.
pub fn meter_pos(amp: f32) -> f32 {
    if amp <= 0.0 { 0.0 } else { meter_pos_db(20.0 * amp.log10()) }
}

pub fn meter_pos_db(db: f32) -> f32 {
    ((db - METER_FLOOR) / (METER_TOP - METER_FLOOR)).clamp(0.0, 1.0)
}

/// Un VU-mètre affiché : niveau qui retombe, crête qui tient.
#[derive(Clone, Copy, Debug)]
pub struct MeterView {
    pub level: f32,
    pub peak: f32,
    peak_at: Instant,
}

impl Default for MeterView {
    fn default() -> MeterView {
        MeterView { level: 0.0, peak: 0.0, peak_at: Instant::now() }
    }
}

impl MeterView {
    /// Fait retomber de `dt` secondes puis applique la crête reçue (`pos` 0..1).
    pub fn update(&mut self, pos: Option<f32>, dt: f32) {
        let now = Instant::now();
        // Retombée ≈ 26 dB/s (échelle normalisée sur 66 dB).
        self.level = (self.level - dt * 0.4).max(0.0);
        if now.duration_since(self.peak_at) > Duration::from_millis(1200) {
            self.peak = (self.peak - dt * 0.6).max(self.level);
        }
        if let Some(v) = pos {
            self.level = self.level.max(v);
            if v >= self.peak {
                self.peak = v;
                self.peak_at = now;
            }
        }
    }

    pub fn moving(&self) -> bool {
        self.level > 0.001 || self.peak > 0.001
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_scale() {
        assert_eq!(meter_pos(0.0), 0.0);
        assert!((meter_pos_db(METER_TOP) - 1.0).abs() < 1e-6);
        assert!(meter_pos(0.5) > meter_pos(0.25));
    }

    #[test]
    fn meter_falls_back() {
        let mut m = MeterView::default();
        m.update(Some(1.0), 0.0);
        m.update(None, 0.5);
        assert!(m.level < 1.0);
        assert_eq!(m.peak, 1.0);
        assert!(m.moving());
    }
}
