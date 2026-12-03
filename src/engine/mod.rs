//! Le daemon : possède la connexion PipeWire, le chemin audio (capture →
//! effets → micro virtuel), les liens, et sert l'état aux clients (fenêtre,
//! `ctl`).
//!
//! Il ne touche JAMAIS aux flux des applications : il ne déplace rien, ne
//! pose aucune cible dans les métadonnées. Il relie seulement le micro choisi
//! à sa propre entrée, et (si demandé) son micro virtuel à une sortie choisie.
//!
//! Modèle d'exécution (comme VeeMeeter) : les callbacks n'empilent que des
//! événements ; une « pompe » les applique puis réconcilie l'état voulu
//! (config) avec le graphe réel. Un micro rebranché ou un WirePlumber
//! redémarré se répare donc tout seul.

mod audio;
mod graph;
pub mod routing;

use crate::config::{self, Config};
use crate::ipc::{self, ClientTx, Inbound, SendError};
use crate::model::*;
use anyhow::{Context, Result};
use audio::{CAPTURE_NAME, SOURCE_NAME, Shared};
use graph::Graph;
use pipewire::{self as pw, properties::properties, types::ObjectType};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LEVEL_PERIOD: Duration = Duration::from_millis(33);
const SAVE_DELAY: Duration = Duration::from_secs(1);
/// Un lien demandé qui n'apparaît pas dans ce délai est recréé.
const LINK_RETRY: Duration = Duration::from_secs(3);

enum Ev {
    Global { id: u32, type_: ObjectType, props: HashMap<String, String> },
    Remove(u32),
    Meta { subject: u32, key: String, value: Option<String> },
    CoreInfo { version: String },
    Running(bool),
    Synced,
    Ipc(Inbound),
    Quit,
}

type Queue = Rc<RefCell<VecDeque<Ev>>>;
type Timer = Rc<pw::loop_::TimerSource<'static>>;

#[derive(Clone)]
struct Waker {
    queue: Queue,
    pump: Rc<RefCell<Option<Timer>>>,
}

impl Waker {
    fn push(&self, ev: Ev) {
        self.queue.borrow_mut().push_back(ev);
        if let Some(t) = self.pump.borrow().as_ref() {
            // Petit délai : les rafales du registre sont traitées d'un bloc.
            t.update_timer(Some(Duration::from_millis(3)), None);
        }
    }
}

struct OwnedLink {
    proxy: pw::link::Link,
    at: Instant,
}

struct ClientState {
    tx: ClientTx,
    subscribed: bool,
    meters: bool,
}

/// Réglages déjà envoyés au thread audio.
#[derive(PartialEq)]
struct Applied {
    effects: Vec<Effect>,
    bypass: bool,
    input_db: f32,
    output_db: f32,
}

struct Engine {
    ml: &'static pw::main_loop::MainLoopRc,
    core: pw::core::CoreRc,
    registry: pw::registry::RegistryRc,
    waker: Waker,
    save_timer: Timer,
    level_timer: Timer,
    levels_running: bool,

    cfg: Config,
    cfg_path: PathBuf,
    synced: bool,
    sync_round: u8,

    graph: Graph,
    shared: Arc<Shared>,
    path: Option<audio::Path>,
    path_failed: Option<Instant>,
    applied: Option<Applied>,
    running: bool,
    links: HashMap<(u32, u32), OwnedLink>,
    metadata: Option<(u32, pw::metadata::Metadata, pw::metadata::MetadataListener)>,
    defaults: HashMap<String, String>,
    presets: Vec<Preset>,
    version: String,

    clients: BTreeMap<u64, ClientState>,
    /// Client qui choisit le micro (`Command::Manage`) et son nom affiché.
    manager: Option<(u64, String)>,
    pongs: Vec<(u64, u64)>,
    last: Option<Snapshot>,
    dirty: bool,
    quitting: bool,
    context: pw::context::ContextRc,
}

pub fn run(cfg_path: PathBuf) -> Result<i32> {
    let cfg = match Config::load(&cfg_path)? {
        Some(c) => c,
        None => {
            log::info!("first run: starting from the Clean voice preset");
            Config { preset: Some("Clean voice".into()), ..Config::default() }
        }
    };
    let listener = ipc::bind()?;

    pw::init();
    let ml: &'static pw::main_loop::MainLoopRc =
        Box::leak(Box::new(pw::main_loop::MainLoopRc::new(None).context("pipewire main loop")?));
    let context = pw::context::ContextRc::new(ml, None).context("pipewire context")?;
    let core = context
        .connect_rc(Some(properties! {
            "application.name" => "EasyPeasyEffects",
            "application.id" => "easypeasyeffects",
            "media.category" => "Manager",
        }))
        .context("connecting to PipeWire (is it running?)")?;
    let registry = core.get_registry_rc().context("pipewire registry")?;
    let lp: &'static pw::loop_::Loop = ml.loop_();

    let waker = Waker { queue: Rc::default(), pump: Rc::default() };
    let exit_code = Rc::new(Cell::new(0));

    let (tx, rx) = pw::channel::channel::<Inbound>();
    ipc::serve(listener, move |m| tx.send(m).is_ok());
    let w = waker.clone();
    let _ipc = rx.attach(lp, move |m| w.push(Ev::Ipc(m)));

    let w = waker.clone();
    let _reg = registry
        .add_listener_local()
        .global(move |g| {
            let props =
                g.props.map(|d| d.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()).unwrap_or_default();
            w.push(Ev::Global { id: g.id, type_: g.type_.clone(), props });
        })
        .global_remove({
            let w = waker.clone();
            move |id| w.push(Ev::Remove(id))
        })
        .register();

    let w = waker.clone();
    let w2 = waker.clone();
    let code = exit_code.clone();
    let _core_listener = core
        .add_listener_local()
        .info(move |info| w.push(Ev::CoreInfo { version: info.version().to_string() }))
        .done(move |id, _seq| {
            if id == pw::core::PW_ID_CORE {
                w2.push(Ev::Synced);
            }
        })
        .error(move |id, _seq, res, message| {
            if res == -2 {
                log::debug!("pipewire: {message} ({id})");
            } else {
                log::warn!("pipewire error on {id}: {message} ({res})");
            }
            if id == pw::core::PW_ID_CORE && res == -32 {
                log::error!("lost the PipeWire connection");
                code.set(1);
                ml.quit();
            }
        })
        .register();
    core.sync(0).context("pipewire sync")?;

    let w = waker.clone();
    let _sigint = lp.add_signal_local(pw::loop_::Signal::INT, move || w.push(Ev::Quit));
    let w = waker.clone();
    let _sigterm = lp.add_signal_local(pw::loop_::Signal::TERM, move || w.push(Ev::Quit));

    let engine: Rc<RefCell<Option<Engine>>> = Rc::default();
    let e = engine.clone();
    let save_timer: Timer = Rc::new(lp.add_timer(move |_| {
        if let Some(e) = e.borrow_mut().as_mut() {
            e.save();
        }
    }));
    let e = engine.clone();
    let level_timer: Timer = Rc::new(lp.add_timer(move |_| {
        if let Some(e) = e.borrow_mut().as_mut() {
            e.send_levels();
        }
    }));
    let e = engine.clone();
    let queue = waker.queue.clone();
    let pump: Timer = Rc::new(lp.add_timer(move |_| {
        let events: Vec<Ev> = queue.borrow_mut().drain(..).collect();
        if let Some(e) = e.borrow_mut().as_mut() {
            e.pump(events);
        }
    }));
    *waker.pump.borrow_mut() = Some(pump);

    let shared = Shared::new(&cfg.effects);
    *engine.borrow_mut() = Some(Engine {
        ml,
        core,
        registry,
        waker: waker.clone(),
        save_timer,
        level_timer,
        levels_running: false,
        cfg,
        cfg_path,
        synced: false,
        sync_round: 0,
        graph: Graph::default(),
        shared,
        path: None,
        path_failed: None,
        applied: None,
        running: false,
        links: HashMap::new(),
        metadata: None,
        defaults: HashMap::new(),
        presets: config::list_presets(),
        version: String::new(),
        clients: BTreeMap::new(),
        manager: None,
        pongs: vec![],
        last: None,
        dirty: true,
        quitting: false,
        context,
    });
    log::info!("EasyPeasyEffects daemon listening on {}", ipc::socket_path().display());
    ml.run();

    if let Some(mut e) = engine.borrow_mut().take() {
        e.save();
        // Le chemin audio d'abord : ses flux tiennent une référence au cœur.
        e.path = None;
        e.links.clear();
        drop(e.context);
    }
    let _ = std::fs::remove_file(ipc::socket_path());
    Ok(exit_code.get())
}

impl Engine {
    fn pump(&mut self, events: Vec<Ev>) {
        for ev in events {
            self.handle(ev);
        }
        if self.quitting {
            self.save();
            self.ml.quit();
            return;
        }
        if self.dirty {
            self.dirty = false;
            self.reconcile();
        }
        self.publish();
    }

    fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Global { id, type_, props } => {
                let get = |k: &str| props.get(k).cloned();
                match type_ {
                    ObjectType::Node => self.graph.add_node(id, &get),
                    ObjectType::Port => self.graph.add_port(id, &get),
                    ObjectType::Link => self.graph.add_link(id, &get),
                    ObjectType::Metadata if get("metadata.name").as_deref() == Some("default") => {
                        self.bind_metadata(id, &props)
                    }
                    _ => return,
                }
                self.dirty = true;
            }
            Ev::Remove(id) => {
                if self.graph.remove(id) {
                    self.dirty = true;
                }
                if self.metadata.as_ref().is_some_and(|m| m.0 == id) {
                    self.metadata = None;
                }
            }
            Ev::Meta { subject, key, value } => {
                if subject == 0 && key.starts_with("default.") {
                    match value.and_then(|v| json_name(&v)) {
                        Some(name) => self.defaults.insert(key, name),
                        None => self.defaults.remove(&key),
                    };
                    self.dirty = true;
                }
            }
            Ev::CoreInfo { version } => self.version = version,
            Ev::Running(on) => self.running = on,
            Ev::Synced => {
                self.sync_round += 1;
                if self.sync_round == 1 {
                    // Les globals sont connus, pas encore les métadonnées : un aller-retour de plus.
                    let _ = self.core.sync(1);
                    return;
                }
                if !self.synced {
                    self.synced = true;
                    self.dirty = true;
                }
            }
            Ev::Ipc(Inbound::Join { client, tx }) => {
                self.clients.insert(client, ClientState { tx, subscribed: false, meters: false });
            }
            Ev::Ipc(Inbound::Leave { client }) => {
                self.clients.remove(&client);
                if self.manager.as_ref().is_some_and(|m| m.0 == client) {
                    self.manager = None;
                }
                self.update_level_timer();
            }
            Ev::Ipc(Inbound::Cmd { client, cmd }) => {
                if let Err(text) = self.command(client, cmd) {
                    self.send_to(client, &Message::Error { text });
                }
            }
            Ev::Quit => self.quitting = true,
        }
    }

    fn command(&mut self, client: u64, cmd: Command) -> Result<(), String> {
        match &cmd {
            Command::Subscribe { meters } => {
                if let Some(c) = self.clients.get_mut(&client) {
                    c.subscribed = true;
                    c.meters = *meters;
                }
                let state = Box::new(self.snapshot());
                self.send_to(client, &Message::State { state });
                self.update_level_timer();
                return Ok(());
            }
            Command::Ping { tag } => {
                self.pongs.push((client, *tag));
                return Ok(());
            }
            Command::Quit => {
                self.quitting = true;
                return Ok(());
            }
            Command::Manage { by } => {
                match by.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
                    Some(b) => {
                        log::info!("microphone picked by {b}");
                        self.manager = Some((client, b.chars().take(64).collect()));
                    }
                    None if self.manager.as_ref().is_some_and(|m| m.0 == client) => self.manager = None,
                    None => {}
                }
                return Ok(());
            }
            Command::SetInput { device: Some(d) } if d == SOURCE_NAME => {
                return Err("the virtual microphone cannot be its own input".into());
            }
            Command::LoadPreset { name } => {
                let p = config::load_preset(name)?;
                self.cfg.set_chain(p);
                self.cfg.preset = Some(name.trim().to_string());
                log::info!("preset {name} loaded");
            }
            Command::SavePreset { name } => {
                config::save_preset(name, &self.cfg.to_preset())?;
                self.cfg.preset = Some(name.trim().to_string());
                self.presets = config::list_presets();
                log::info!("preset {name} saved");
            }
            Command::DeletePreset { name } => {
                config::delete_preset(name)?;
                if self.cfg.preset.as_deref() == Some(name.trim()) {
                    self.cfg.preset = None;
                }
                self.presets = config::list_presets();
            }
            _ => {
                if !self.cfg.apply(&cmd)? {
                    return Ok(());
                }
            }
        }
        self.save_timer.update_timer(Some(SAVE_DELAY), None);
        self.dirty = true;
        Ok(())
    }

    fn update_level_timer(&mut self) {
        let want = self.clients.values().any(|c| c.meters);
        if want != self.levels_running {
            self.levels_running = want;
            self.level_timer.update_timer(want.then_some(LEVEL_PERIOD), want.then_some(LEVEL_PERIOD));
        }
    }

    // ------------------------------------------------------------- graphe

    fn bind_metadata(&mut self, id: u32, props: &HashMap<String, String>) {
        let mut dict = pw::properties::PropertiesBox::new();
        for (k, v) in props {
            dict.insert(k.as_str(), v.as_str());
        }
        let global = pw::registry::GlobalObject {
            id,
            permissions: pw::permissions::PermissionFlags::all(),
            type_: ObjectType::Metadata,
            version: 3,
            props: Some(dict),
        };
        let meta: pw::metadata::Metadata = match self.registry.bind(&global) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("cannot bind default metadata: {e}");
                return;
            }
        };
        let w = self.waker.clone();
        let listener = meta
            .add_listener_local()
            .property(move |subject, key, _type, value| {
                if let Some(key) = key {
                    w.push(Ev::Meta { subject, key: key.to_string(), value: value.map(str::to_string) });
                }
                0
            })
            .register();
        self.metadata = Some((id, meta, listener));
    }

    fn is_capture_device(class: &str, name: &str) -> bool {
        matches!(class, "Audio/Source" | "Audio/Source/Virtual" | "Audio/Duplex") && name != SOURCE_NAME
    }

    fn is_target(class: &str) -> bool {
        matches!(class, "Audio/Sink" | "Audio/Duplex")
    }

    fn devices(&self) -> Vec<Device> {
        let mut out: Vec<Device> = self
            .graph
            .nodes
            .values()
            .filter(|n| Self::is_capture_device(&n.class, &n.name) || Self::is_target(&n.class))
            .map(|n| Device {
                name: n.name.clone(),
                description: n.description.clone(),
                capture: Self::is_capture_device(&n.class, &n.name),
                virtual_: !(n.name.starts_with("alsa_") || n.name.starts_with("bluez_")),
            })
            .collect();
        out.sort_by(|a, b| (a.virtual_, &a.description).cmp(&(b.virtual_, &b.description)));
        out
    }

    /// Micro réellement lu : celui de la config, sinon le défaut du système
    /// (jamais notre propre micro virtuel : ce serait une boucle).
    fn resolved_input(&self) -> Option<String> {
        if let Some(d) = &self.cfg.input {
            return Some(d.clone());
        }
        let default = self
            .defaults
            .get("default.audio.source")
            .or_else(|| self.defaults.get("default.configured.audio.source"))
            .filter(|d| d.as_str() != SOURCE_NAME)
            .cloned();
        if let Some(d) = default
            && self.graph.node_by_name(&d).is_some()
        {
            return Some(d);
        }
        let candidates: Vec<(&str, &str)> = self
            .graph
            .nodes
            .values()
            .filter(|n| Self::is_capture_device(&n.class, &n.name))
            .map(|n| (n.name.as_str(), n.description.as_str()))
            .collect();
        routing::pick_device(&candidates, None, true)
    }

    /// Ports de sortie utiles. Les sources virtuelles (null-sink en
    /// `Audio/Source/Virtual`, comme celles de VeeMeeter) marquent leurs ports
    /// de capture `port.monitor` : pour une source, tous les ports comptent.
    /// Ailleurs (sorties, flux), les ports monitor sont écartés.
    fn output_ports(&self, node: u32) -> Vec<routing::P<'_>> {
        let source = self.graph.nodes.get(&node).is_some_and(|n| n.class.starts_with("Audio/Source"));
        self.graph
            .ports_of(node, true)
            .into_iter()
            .filter(|p| source || !p.monitor)
            .map(|p| routing::P { id: p.id, channel: &p.channel })
            .collect()
    }

    fn input_ports(&self, node: u32) -> Vec<routing::P<'_>> {
        self.graph.ports_of(node, false).into_iter().map(|p| routing::P { id: p.id, channel: &p.channel }).collect()
    }

    fn reconcile(&mut self) {
        if !self.synced {
            return;
        }
        let input = self.resolved_input();
        let input_node = input.as_deref().and_then(|n| self.graph.node_by_name(n)).map(|n| n.id);
        // Un micro mono reste mono ; au-delà, les deux premiers canaux sont moyennés.
        let channels = input_node.map_or(1, |id| self.output_ports(id).len().clamp(1, 2));

        // 1. Chemin audio : recréé si le nombre de canaux ou le nom change.
        let stale = self.path.as_ref().is_some_and(|p| p.channels != channels || p.name != self.cfg.name);
        if stale {
            log::info!("rebuilding the audio path ({channels} ch, {:?})", self.cfg.name);
            self.drop_links();
            self.path = None;
            self.applied = None;
            self.running = false;
        }
        if self.path.is_none() && self.path_failed.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            let w = self.waker.clone();
            match audio::Path::new(
                &self.core,
                self.shared.clone(),
                &self.cfg.effects,
                channels,
                &self.cfg.name,
                move |on| w.push(Ev::Running(on)),
            ) {
                Ok(p) => {
                    self.path = Some(p);
                    self.path_failed = None;
                    self.applied = None;
                }
                Err(e) => {
                    log::error!("cannot create the audio path: {e}");
                    self.path_failed = Some(Instant::now());
                }
            }
        }

        // 2. Réglages vers le thread audio.
        let want = Applied {
            effects: self.cfg.effects.clone(),
            bypass: self.cfg.bypass,
            input_db: self.cfg.input_gain_db,
            output_db: self.cfg.output_gain_db,
        };
        if self.applied.as_ref() != Some(&want) {
            let rebuild =
                self.applied.as_ref().is_some_and(|a| chain_signature(&a.effects) != chain_signature(&want.effects));
            audio::push_settings(&self.shared, &want.effects, want.bypass, want.input_db, want.output_db, rebuild);
            self.applied = Some(want);
        }

        // 3. Liens.
        let desired = self.desired_links(input_node);
        let now = Instant::now();
        let mut drop_keys = vec![];
        for (key, l) in &self.links {
            let gone = !self.graph.ports.contains_key(&key.0) || !self.graph.ports.contains_key(&key.1);
            let failed = !self.graph.has_link(key.0, key.1) && now.duration_since(l.at) > LINK_RETRY;
            if !desired.contains(key) || gone || failed {
                drop_keys.push(*key);
            }
        }
        for key in drop_keys {
            if let Some(l) = self.links.remove(&key) {
                let _ = self.core.destroy_object(l.proxy);
            }
        }
        for key in desired {
            if self.links.contains_key(&key) || self.graph.has_link(key.0, key.1) {
                continue;
            }
            let (Some(op), Some(ip)) = (self.graph.ports.get(&key.0), self.graph.ports.get(&key.1)) else { continue };
            match self.core.create_object::<pw::link::Link>(
                "link-factory",
                &properties! {
                    "link.output.node" => op.node.to_string(),
                    "link.output.port" => key.0.to_string(),
                    "link.input.node" => ip.node.to_string(),
                    "link.input.port" => key.1.to_string(),
                    "object.linger" => "false",
                },
            ) {
                Ok(proxy) => {
                    self.links.insert(key, OwnedLink { proxy, at: now });
                }
                Err(e) => log::warn!("cannot link {key:?}: {e}"),
            }
        }
    }

    fn desired_links(&self, input_node: Option<u32>) -> Vec<(u32, u32)> {
        let mut out = vec![];
        let capture = self.graph.node_by_name(CAPTURE_NAME).map(|n| n.id);
        if let (Some(mic), Some(cap)) = (input_node, capture) {
            // Pas plus de canaux que le flux de capture n'en a.
            let ins = self.input_ports(cap);
            let outs: Vec<_> = self.output_ports(mic).into_iter().take(ins.len().max(1)).collect();
            out.extend(routing::match_ports(&outs, &ins));
        }
        let source = self.graph.node_by_name(SOURCE_NAME).map(|n| n.id);
        let target = self.cfg.target.as_deref().and_then(|t| self.graph.node_by_name(t)).map(|n| n.id);
        if let (Some(src), Some(sink)) = (source, target) {
            out.extend(routing::match_ports(&self.output_ports(src), &self.input_ports(sink)));
        }
        out
    }

    fn drop_links(&mut self) {
        for (_, l) in self.links.drain() {
            let _ = self.core.destroy_object(l.proxy);
        }
    }

    // ------------------------------------------------------------- clients

    fn snapshot(&self) -> Snapshot {
        let input = self.resolved_input();
        let input_online = input.as_deref().is_some_and(|n| self.graph.node_by_name(n).is_some());
        let target_online = self.cfg.target.as_deref().is_some_and(|n| self.graph.node_by_name(n).is_some());
        Snapshot {
            config: self.cfg.clone(),
            devices: self.devices(),
            presets: self.presets.clone(),
            input_resolved: input,
            input_online,
            target_online,
            source_name: SOURCE_NAME.into(),
            running: self.running && input_online,
            latency_ms: (self.shared.latency_ms() * 10.0).round() / 10.0,
            pipewire_version: self.version.clone(),
            managed_by: self.manager.as_ref().map(|m| m.1.clone()),
        }
    }

    fn publish(&mut self) {
        if self.clients.values().any(|c| c.subscribed) {
            let snap = self.snapshot();
            // La latence bouge tout le temps : elle ne suffit pas à republier.
            let same =
                self.last.as_ref().is_some_and(|l| Snapshot { latency_ms: snap.latency_ms, ..l.clone() } == snap);
            if !same {
                let line = ipc::encode(&Message::State { state: Box::new(snap.clone()) });
                self.broadcast(&line, |c| c.subscribed);
                self.last = Some(snap);
            }
        } else {
            self.last = None;
        }
        for (client, tag) in std::mem::take(&mut self.pongs) {
            self.send_to(client, &Message::Pong { tag });
        }
    }

    fn broadcast(&mut self, line: &ipc::Line, filter: impl Fn(&ClientState) -> bool) {
        let mut gone = vec![];
        for (id, c) in &self.clients {
            if filter(c)
                && let Err(SendError::Gone) = c.tx.send(line.clone())
            {
                gone.push(*id);
            }
        }
        if !gone.is_empty() {
            for id in gone {
                self.clients.remove(&id);
            }
            self.update_level_timer();
        }
    }

    fn send_to(&mut self, client: u64, msg: &Message) {
        if let Some(c) = self.clients.get(&client) {
            let _ = c.tx.send(ipc::encode(msg));
        }
    }

    fn send_levels(&mut self) {
        let (input, output) = self.shared.take_peaks();
        let effects =
            self.cfg.effects.iter().enumerate().map(|(i, e)| (e.id.clone(), self.shared.activity(i))).collect();
        let line = ipc::encode(&Message::Levels { levels: Levels { input, output, effects } });
        self.broadcast(&line, |c| c.meters);
        // Rafraîchit la latence affichée de temps en temps.
        if let Some(last) = self.last.as_mut() {
            last.latency_ms = (self.shared.latency_ms() * 10.0).round() / 10.0;
        }
    }

    fn save(&mut self) {
        match self.cfg.save(&self.cfg_path) {
            Ok(()) => log::debug!("config saved to {}", self.cfg_path.display()),
            Err(e) => log::error!("cannot save config: {e:#}"),
        }
    }
}

/// `{"name":"alsa_input…"}` → `alsa_input…`
fn json_name(v: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(v).ok()?.get("name")?.as_str().map(str::to_string)
}
