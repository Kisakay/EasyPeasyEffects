//! `easypeasyeffects ctl …` : piloter le daemon depuis un terminal ou un script.

use crate::ipc::Client;
use crate::model::*;
use anyhow::{Result, anyhow, bail};
use argh::FromArgs;
use std::time::Duration;

/// Control the running daemon.
#[derive(FromArgs)]
#[argh(subcommand, name = "ctl")]
pub struct CtlArgs {
    /// print the state as JSON instead of text
    #[argh(switch)]
    json: bool,
    #[argh(subcommand)]
    cmd: CtlCmd,
}

#[derive(FromArgs)]
#[argh(subcommand)]
enum CtlCmd {
    Status(Status),
    Input(Input),
    Target(Target),
    Name(Name),
    Bypass(Bypass),
    Gain(Gain),
    Add(Add),
    Remove(Remove),
    Move(Move),
    Toggle(Toggle),
    Set(Set),
    Band(BandCmd),
    Reset(Reset),
    Preset(PresetCmd),
    Quit(Quit),
}

/// Show the microphone, the output and the effect chain.
#[derive(FromArgs)]
#[argh(subcommand, name = "status")]
struct Status {}

/// Pick the microphone to clean up: a device name or description, or `default`.
#[derive(FromArgs)]
#[argh(subcommand, name = "input")]
struct Input {
    #[argh(positional)]
    device: String,
}

/// Also send the cleaned voice to an output (e.g. a VeeMeeter strip), or `none`.
#[derive(FromArgs)]
#[argh(subcommand, name = "target")]
struct Target {
    #[argh(positional)]
    sink: String,
}

/// Rename the virtual microphone.
#[derive(FromArgs)]
#[argh(subcommand, name = "name")]
struct Name {
    #[argh(positional)]
    name: String,
}

/// Bypass every effect: on, off or toggle (default).
#[derive(FromArgs)]
#[argh(subcommand, name = "bypass")]
struct Bypass {
    #[argh(positional, default = "String::from(\"toggle\")")]
    state: String,
}

/// Set the input or output gain in dB (write `-- -6` for negative values).
#[derive(FromArgs)]
#[argh(subcommand, name = "gain")]
struct Gain {
    /// stage: in or out
    #[argh(positional)]
    stage: String,
    #[argh(positional)]
    db: f32,
}

/// Add an effect: denoise, gate, eq, comp, autogain, pitch or limiter.
#[derive(FromArgs)]
#[argh(subcommand, name = "add")]
struct Add {
    #[argh(positional)]
    kind: String,
    /// position in the chain, from 1 (default: at the end)
    #[argh(option)]
    at: Option<usize>,
}

/// Remove an effect.
#[derive(FromArgs)]
#[argh(subcommand, name = "remove")]
struct Remove {
    #[argh(positional)]
    id: String,
}

/// Move an effect: up, down, or a signed number of places.
#[derive(FromArgs)]
#[argh(subcommand, name = "move")]
struct Move {
    #[argh(positional)]
    id: String,
    #[argh(positional)]
    by: String,
}

/// Turn an effect on, off or toggle it (default).
#[derive(FromArgs)]
#[argh(subcommand, name = "toggle")]
struct Toggle {
    #[argh(positional)]
    id: String,
    #[argh(positional, default = "String::from(\"toggle\")")]
    state: String,
}

/// Change a setting: `set comp1 ratio 4`, `set eq1 b2.gain 3` (see `status`).
#[derive(FromArgs)]
#[argh(subcommand, name = "set")]
struct Set {
    #[argh(positional)]
    id: String,
    #[argh(positional)]
    param: String,
    #[argh(positional)]
    value: String,
}

/// Add an equalizer band (`band eq1 add`) or remove one (`band eq1 remove 3`).
#[derive(FromArgs)]
#[argh(subcommand, name = "band")]
struct BandCmd {
    #[argh(positional)]
    id: String,
    #[argh(positional)]
    action: String,
    #[argh(positional)]
    band: Option<usize>,
}

/// Put an effect back to its default settings.
#[derive(FromArgs)]
#[argh(subcommand, name = "reset")]
struct Reset {
    #[argh(positional)]
    id: String,
}

/// Presets: `preset list`, `preset load <name>`, `preset save <name>`, `preset delete <name>`.
#[derive(FromArgs)]
#[argh(subcommand, name = "preset")]
struct PresetCmd {
    #[argh(positional)]
    action: String,
    #[argh(positional)]
    name: Option<String>,
}

/// Stop the daemon (the virtual microphone disappears).
#[derive(FromArgs)]
#[argh(subcommand, name = "quit")]
struct Quit {}

pub fn run(args: CtlArgs) -> i32 {
    match exec(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("easypeasyeffects: {e:#}");
            1
        }
    }
}

fn toggle(s: &str) -> Result<Option<bool>> {
    Ok(match s {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        "toggle" => None,
        _ => bail!("expected on, off or toggle"),
    })
}

/// Valeur d'un réglage : nombre (unités tolérées), ou type de bande par son nom.
fn parse_value(param: &str, v: &str) -> Result<f32> {
    if param.ends_with(".kind") || param.ends_with(".type") {
        let norm = v.to_ascii_lowercase().replace(['-', ' '], "_");
        if let Some(i) = BandKind::ALL.iter().position(|k| {
            let label = k.label().to_ascii_lowercase().replace(' ', "_");
            label == norm || label.replace('_', "") == norm
        }) {
            return Ok(i as f32);
        }
    }
    // `4:1` (ratio) → 4 ; `-30dB`, `40%`, `120ms` → le nombre.
    let t = v.trim().split(':').next().unwrap_or("").trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    let n: f32 = t.parse().map_err(|_| anyhow!("expected a number, got {v}"))?;
    // `40%` → 0.4 pour les réglages en pourcentage.
    Ok(if v.trim().ends_with('%') { n / 100.0 } else { n })
}

/// Trouve un périphérique par nom de nœud ou par description.
fn find_device(state: &Snapshot, query: &str, capture: bool) -> Result<String> {
    let pool: Vec<&Device> = state.devices.iter().filter(|d| d.capture == capture).collect();
    if let Some(d) = pool.iter().find(|d| d.name == query || d.description == query) {
        return Ok(d.name.clone());
    }
    let q = query.to_lowercase();
    let hits: Vec<&&Device> = pool.iter().filter(|d| d.description.to_lowercase().contains(&q)).collect();
    match hits.as_slice() {
        [one] => Ok(one.name.clone()),
        [] => bail!("unknown device {query} (see `easypeasyeffects ctl status`)"),
        _ => bail!(
            "{query} matches several devices: {}",
            hits.iter().map(|d| d.description.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

fn exec(args: CtlArgs) -> Result<()> {
    let mut client = Client::connect().map_err(|e| {
        anyhow!(
            "{e:#}\nis the daemon running? start it with `easypeasyeffects daemon` or `systemctl --user start easypeasyeffects`"
        )
    })?;
    client.set_read_timeout(Some(Duration::from_secs(5)))?;
    client.send(&Command::Subscribe { meters: false })?;
    let state = loop {
        match client.recv()? {
            Message::State { state } => break state,
            Message::Error { text } => bail!(text),
            _ => {}
        }
    };
    let cmd = match args.cmd {
        CtlCmd::Status(_) => {
            if args.json {
                println!("{}", serde_json::to_string_pretty(&state)?);
            } else {
                print_status(&state);
            }
            return Ok(());
        }
        CtlCmd::Input(i) => match i.device.as_str() {
            "default" | "-" => Command::SetInput { device: None },
            q => Command::SetInput { device: Some(find_device(&state, q, true)?) },
        },
        CtlCmd::Target(t) => match t.sink.as_str() {
            "none" | "-" | "off" => Command::SetTarget { sink: None },
            q => Command::SetTarget { sink: Some(find_device(&state, q, false)?) },
        },
        CtlCmd::Name(n) => Command::SetName { name: n.name },
        CtlCmd::Bypass(b) => Command::Bypass { on: toggle(&b.state)? },
        CtlCmd::Gain(g) => {
            let stage = match g.stage.as_str() {
                "in" | "input" => Stage::Input,
                "out" | "output" => Stage::Output,
                _ => bail!("the stage is `in` or `out`"),
            };
            Command::Gain { stage, db: g.db }
        }
        CtlCmd::Add(a) => {
            let kind = EffectKind::parse(&a.kind).ok_or_else(|| {
                anyhow!("unknown effect {} (denoise, gate, eq, comp, autogain, pitch, limiter)", a.kind)
            })?;
            Command::AddEffect { kind, index: a.at.map(|n| n.saturating_sub(1)) }
        }
        CtlCmd::Remove(r) => Command::RemoveEffect { id: r.id },
        CtlCmd::Move(m) => {
            let delta = match m.by.as_str() {
                "up" => -1,
                "down" => 1,
                n => n.parse().map_err(|_| anyhow!("expected up, down or a number"))?,
            };
            Command::MoveEffect { id: m.id, delta }
        }
        CtlCmd::Toggle(t) => Command::Enable { id: t.id, on: toggle(&t.state)? },
        CtlCmd::Set(s) => {
            let value = parse_value(&s.param, &s.value)?;
            Command::SetParam { id: s.id, param: s.param, value }
        }
        CtlCmd::Band(b) => match (b.action.as_str(), b.band) {
            ("add", _) => Command::AddBand { id: b.id },
            ("remove", Some(band)) => Command::RemoveBand { id: b.id, band },
            _ => bail!("use `band <id> add` or `band <id> remove <number>`"),
        },
        CtlCmd::Reset(r) => Command::ResetEffect { id: r.id },
        CtlCmd::Preset(p) => match (p.action.as_str(), p.name) {
            ("list", _) => {
                for pr in &state.presets {
                    let current = state.config.preset.as_deref() == Some(pr.name.as_str());
                    let tag = if pr.builtin { " (built-in)" } else { "" };
                    println!("{} {}{tag}", if current { "*" } else { " " }, pr.name);
                }
                return Ok(());
            }
            ("load", Some(name)) => Command::LoadPreset { name },
            ("save", Some(name)) => Command::SavePreset { name },
            ("delete", Some(name)) => Command::DeletePreset { name },
            _ => bail!("use `preset list`, or `preset load|save|delete <name>`"),
        },
        CtlCmd::Quit(_) => {
            client.send(&Command::Quit)?;
            return Ok(());
        }
    };
    client.send(&cmd)?;
    client.send(&Command::Ping { tag: 1 })?;
    loop {
        match client.recv()? {
            Message::Error { text } => bail!(text),
            Message::Pong { .. } => return Ok(()),
            _ => {}
        }
    }
}

fn describe(state: &Snapshot, name: &str) -> String {
    state.devices.iter().find(|d| d.name == name).map_or_else(|| name.to_string(), |d| d.description.clone())
}

fn print_status(st: &Snapshot) {
    let c = &st.config;
    let input = match (&c.input, &st.input_resolved) {
        (Some(d), _) => describe(st, d),
        (None, Some(d)) => format!("{} (system default)", describe(st, d)),
        (None, None) => "none found".into(),
    };
    let online = if st.input_online { "" } else { "  [unplugged]" };
    let by = st.managed_by.as_ref().map(|b| format!("  (picked by {b})")).unwrap_or_default();
    println!("MICROPHONE   {input}{online}{by}");
    println!("VIRTUAL MIC  {}  ({})", c.name, st.source_name);
    match &c.target {
        Some(t) => {
            let off = if st.target_online { "" } else { "  [unplugged]" };
            println!("ALSO SENT TO {}{off}", describe(st, t));
        }
        None => println!("ALSO SENT TO nothing (apps record from the virtual mic)"),
    }
    let state = if c.bypass {
        "bypassed"
    } else if st.running {
        "running"
    } else {
        "idle"
    };
    println!(
        "STATE        {state} · in {:+.1} dB · out {:+.1} dB · latency ~{:.0} ms",
        c.input_gain_db, c.output_gain_db, st.latency_ms
    );
    if let Some(p) = &c.preset {
        println!("PRESET       {p}");
    }
    println!();
    println!("EFFECTS");
    if c.effects.is_empty() {
        println!("  (none — add one with `easypeasyeffects ctl add denoise`)");
    }
    for (i, e) in c.effects.iter().enumerate() {
        let on = if e.enabled { "on " } else { "off" };
        println!("  {}. {:<10} {on}  {}", i + 1, e.id, e.kind().label());
        if let Params::Equalizer { bands } = &e.params {
            for (b, band) in bands.iter().enumerate() {
                let gain = if band.kind.has_gain() { format!(" {:+.1} dB", band.gain_db) } else { String::new() };
                println!("       b{} {:<10} {:>7.0} Hz  q {:.2}{gain}", b + 1, band.kind.label(), band.freq, band.q);
            }
        } else {
            let parts: Vec<String> =
                e.params
                    .specs()
                    .iter()
                    .filter_map(|s| e.params.get(&s.name).map(|v| (s, v)))
                    .map(|(s, v)| {
                        if s.unit == "%" { format!("{}={:.0}%", s.name, v * 100.0) } else { format!("{}={v}", s.name) }
                    })
                    .collect();
            println!("       {}", parts.join("  "));
        }
    }
    println!();
    println!("MICROPHONES");
    for d in st.devices.iter().filter(|d| d.capture) {
        println!("  {}  {}", d.description, d.name);
    }
    println!("OUTPUTS");
    for d in st.devices.iter().filter(|d| !d.capture) {
        println!("  {}  {}", d.description, d.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_parse_with_units() {
        assert_eq!(parse_value("ratio", "4:1").unwrap(), 4.0);
        assert_eq!(parse_value("threshold_db", "-30dB").unwrap(), -30.0);
        assert_eq!(parse_value("mix", "40%").unwrap(), 0.4);
        assert_eq!(parse_value("b1.kind", "low cut").unwrap(), 0.0);
        assert_eq!(parse_value("b1.kind", "high-shelf").unwrap(), 3.0);
        assert!(parse_value("ratio", "lots").is_err());
    }
}
