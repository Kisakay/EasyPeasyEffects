//! Fenêtre en libcosmic (toolkit de COSMIC, sur iced) : barre de titre et
//! thème du système, couleurs de marque pour les VU-mètres et l'activité des
//! effets. Simple client du daemon : l'état vient du socket (`link`), chaque
//! geste devient une `Command`.

use super::instance::{self, Order};
use super::link::{self, MeterView, Shared, meter_pos, meter_pos_db};
use super::theme as T;
use crate::dsp::fx::Biquad;
use crate::model::*;
use cosmic::app::{Core, Task};
use cosmic::iced::{self, Alignment, Background, Border, Color, Length, Point, Rectangle, Size, Subscription, mouse};
use cosmic::prelude::*;
use cosmic::widget::{self, button, canvas, container, popover, text};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const REPO_URL: &str = "https://github.com/Kisakay/EasyPeasyEffects";
pub const ISSUE_URL: &str = "https://github.com/Kisakay/EasyPeasyEffects/issues/new";

/// Pseudo-effet des deux gains (entrée / sortie) dans les tables de glissé.
const GAIN: &str = "@gain";
const LABEL_W: f32 = 120.0;
const VALUE_W: f32 = 76.0;
/// Bornes de l'égaliseur (mêmes que `Params::set`).
const FREQ_MIN: f32 = 20.0;
const FREQ_MAX: f32 = 20_000.0;

/// Ordres reçus d'une autre instance (`show`), relevés à chaque tic.
static ORDERS: Mutex<Vec<Order>> = Mutex::new(Vec::new());

pub fn listen_orders(listener: std::os::unix::net::UnixListener) {
    instance::listen(listener, |order| ORDERS.lock().unwrap().push(order));
}

pub fn run(spawn: bool) -> i32 {
    let settings = cosmic::app::Settings::default()
        .size(Size::new(920.0, 780.0))
        .size_limits(iced::Limits::NONE.min_width(560.0).min_height(420.0))
        // Coins arrondis de COSMIC = fenêtre transparente, sûre seulement sous
        // Wayland : sous X11 sans compositeur, elle s'afficherait noire.
        .transparent(std::env::var_os("WAYLAND_DISPLAY").is_some());
    match cosmic::app::run::<App>(settings, spawn) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("easypeasyeffects: cannot open the window: {e}");
            1
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Popup {
    Presets,
    Add,
    About,
    Effect(String),
}

#[derive(Clone, Debug)]
pub enum Message {
    Tick,
    Cmd(Command),
    Popup(Option<Popup>),
    /// Réglage `(effet, nom)` pendant un glissé ; `GAIN` pour les gains.
    Param(String, String, f32),
    ParamDone(String, String),
    /// Molette sur un curseur survolé.
    Wheel(String, String, mouse::ScrollDelta),
    NameInput(String),
    NameSubmit,
    PresetName(String),
    SavePreset,
    Open(&'static str),
}

pub struct App {
    core: Core,
    shared: Arc<Mutex<Shared>>,
    snap: Option<Snapshot>,
    connected: bool,
    status: String,
    error: Option<String>,
    input_meter: MeterView,
    output_meter: MeterView,
    /// Activité de chaque effet (dB ou probabilité, selon `EffectKind::activity`).
    activity: HashMap<String, f32>,
    last: Instant,
    popup: Option<Popup>,
    /// Valeurs pendant un glissé (l'écho du daemon arrive après).
    dragging: HashMap<(String, String), f32>,
    /// Valeurs posées à la molette, prioritaires jusqu'à l'écho du daemon.
    wheel: HashMap<(String, String), (f32, Instant)>,
    name_edit: Option<String>,
    preset_name: String,
}

impl App {
    fn send(&self, cmd: Command) {
        self.shared.lock().unwrap().send(&cmd);
    }

    /// Valeur affichée : glissé en cours, puis molette récente, puis daemon.
    fn value(&self, id: &str, name: &str) -> f32 {
        let key = (id.to_string(), name.to_string());
        if let Some(v) = self.dragging.get(&key) {
            return *v;
        }
        if let Some((v, _)) = self.wheel.get(&key).filter(|(_, at)| fresh(*at)) {
            return *v;
        }
        let Some(st) = &self.snap else { return 0.0 };
        if id == GAIN {
            return if name == "input" { st.config.input_gain_db } else { st.config.output_gain_db };
        }
        st.config.effect(id).and_then(|e| e.params.get(name)).unwrap_or(0.0)
    }

    /// Envoie la commande qui règle `(id, name)`.
    fn push(&self, id: String, name: String, value: f32) {
        if id == GAIN {
            let stage = if name == "input" { Stage::Input } else { Stage::Output };
            self.send(Command::Gain { stage, db: value });
        } else {
            self.send(Command::SetParam { id, param: name, value });
        }
    }

    /// Bornes `(min, max, pas)` d'un réglage.
    fn bounds(&self, id: &str, name: &str) -> Option<(f32, f32, f32)> {
        if id == GAIN {
            return Some((MIN_GAIN_DB, MAX_GAIN_DB, 0.5));
        }
        if let Some((_, field)) = name.split_once('.') {
            return match field {
                "freq" => Some((FREQ_MIN, FREQ_MAX, 0.0)),
                "gain" => Some((-24.0, 24.0, 0.5)),
                "q" => Some((0.1, 10.0, 0.01)),
                _ => None,
            };
        }
        let e = self.snap.as_ref()?.config.effect(id)?;
        e.params.specs().into_iter().find(|s| s.name == name).map(|s| (s.min, s.max, s.step))
    }

    /// Ouvre un popup, ou le ferme s'il était déjà ouvert.
    fn toggle(&mut self, p: Option<Popup>) {
        self.popup = if p.is_some() && p == self.popup { None } else { p };
    }
}

impl cosmic::Application for App {
    type Executor = cosmic::executor::Default;
    type Flags = bool;
    type Message = Message;
    const APP_ID: &'static str = "easypeasyeffects";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, spawn: bool) -> (Self, Task<Message>) {
        let shared = Shared::new();
        link::start_connection(shared.clone(), spawn);
        let mut app = App {
            core,
            shared,
            snap: None,
            connected: false,
            status: "connecting…".into(),
            error: None,
            input_meter: MeterView::default(),
            output_meter: MeterView::default(),
            activity: HashMap::new(),
            last: Instant::now(),
            popup: None,
            dragging: HashMap::new(),
            wheel: HashMap::new(),
            name_edit: None,
            preset_name: String::new(),
        };
        app.set_header_title("EasyPeasyEffects".into());
        let title = app.core.main_window_id().map(|id| app.set_window_title("EasyPeasyEffects".into(), id));
        (app, title.unwrap_or_else(Task::none))
    }

    fn subscription(&self) -> Subscription<Message> {
        // 30 images/s tant qu'un VU-mètre bouge, 10 au repos, 4 sans daemon.
        let moving = self.input_meter.moving() || self.output_meter.moving();
        let period = match (self.connected, moving) {
            (true, true) => 33,
            (true, false) => 100,
            (false, _) => 250,
        };
        iced::time::every(Duration::from_millis(period)).map(|_| Message::Tick)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                let levels = {
                    let mut s = self.shared.lock().unwrap();
                    if s.error.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(6)) {
                        s.error = None;
                    }
                    self.snap = s.state.clone();
                    self.connected = s.connected;
                    self.status = s.status.clone();
                    self.error = s.error.as_ref().map(|e| e.0.clone());
                    let fresh = s.levels_at.is_some_and(|t| t.elapsed() < Duration::from_millis(300));
                    fresh.then(|| std::mem::take(&mut s.levels))
                };
                let dt = self.last.elapsed().as_secs_f32().min(0.2);
                self.last = Instant::now();
                self.input_meter.update(levels.as_ref().map(|l| meter_pos(l.input)), dt);
                self.output_meter.update(levels.as_ref().map(|l| meter_pos(l.output)), dt);
                match levels {
                    Some(l) => self.activity = l.effects.into_iter().collect(),
                    None if !self.connected => self.activity.clear(),
                    None => {}
                }
                self.wheel.retain(|_, (_, at)| fresh(*at));
                let mut tasks = vec![];
                for order in std::mem::take(&mut *ORDERS.lock().unwrap()) {
                    match order {
                        Order::Show => {
                            if let Some(id) = self.core.main_window_id() {
                                tasks.push(iced::window::minimize(id, false));
                                tasks.push(iced::window::gain_focus(id));
                            }
                        }
                        Order::Quit => tasks.push(iced::exit()),
                    }
                }
                return Task::batch(tasks);
            }
            Message::Cmd(cmd) => {
                if matches!(
                    cmd,
                    Command::RemoveEffect { .. }
                        | Command::AddEffect { .. }
                        | Command::LoadPreset { .. }
                        | Command::ResetEffect { .. }
                ) {
                    self.popup = None;
                }
                self.send(cmd);
            }
            Message::Popup(p) => self.toggle(p),
            Message::Param(id, name, v) => {
                let v = match self.bounds(&id, &name) {
                    Some((_, _, step)) if step > 0.0 => snap(v, step),
                    _ => v,
                };
                self.dragging.insert((id.clone(), name.clone()), v);
                self.push(id, name, v);
            }
            Message::ParamDone(id, name) => {
                self.dragging.remove(&(id, name));
            }
            Message::Wheel(id, name, delta) => {
                let Some((min, max, step)) = self.bounds(&id, &name) else { return Task::none() };
                let notches = wheel_notches(delta);
                let base = self.value(&id, &name);
                let v = if name.ends_with(".freq") {
                    // Fréquence : un cran = un sixième d'octave.
                    (base * 2f32.powf(notches / 6.0)).round()
                } else {
                    snap(base + notches * ((max - min) / 60.0).max(step), step)
                };
                let v = v.clamp(min, max);
                self.wheel.insert((id.clone(), name.clone()), (v, Instant::now()));
                self.push(id, name, v);
            }
            Message::NameInput(v) => self.name_edit = Some(v),
            Message::NameSubmit => {
                if let Some(name) = self.name_edit.take() {
                    let name = name.trim().to_string();
                    let current = self.snap.as_ref().map(|s| s.config.name.clone());
                    if !name.is_empty() && Some(&name) != current.as_ref() {
                        self.send(Command::SetName { name });
                    }
                }
            }
            Message::PresetName(v) => self.preset_name = v,
            Message::SavePreset => {
                let name = self.preset_name.trim().to_string();
                if !name.is_empty() {
                    self.send(Command::SavePreset { name });
                    self.preset_name.clear();
                    self.popup = None;
                }
            }
            Message::Open(url) => {
                self.popup = None;
                open_url(url);
            }
        }
        Task::none()
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let Some(st) = &self.snap else { return vec![] };
        let presets = {
            let label = st.config.preset.clone().unwrap_or_else(|| "Presets".into());
            let b = button::text(label).on_press(Message::Popup(Some(Popup::Presets)));
            let mut p = popover(b).position(popover::Position::Bottom).on_close(Message::Popup(None));
            if self.popup == Some(Popup::Presets) {
                p = p.popup(menu_box(self.presets_menu(st)));
            }
            p
        };
        let add = {
            let full = st.config.effects.len() >= MAX_EFFECTS;
            let b = button::text("+ Add effect").on_press_maybe((!full).then_some(Message::Popup(Some(Popup::Add))));
            let mut p = popover(b).position(popover::Position::Bottom).on_close(Message::Popup(None));
            if self.popup == Some(Popup::Add) {
                let mut col = widget::column::with_capacity(EffectKind::ALL.len()).spacing(2);
                for kind in EffectKind::ALL {
                    let entry = widget::column::with_capacity(2)
                        .push(text::body(kind.label()))
                        .push(text::caption(kind.blurb()));
                    col = col.push(
                        button::custom(entry)
                            .class(cosmic::theme::Button::MenuItem)
                            .padding([6, 8])
                            .width(Length::Fill)
                            .on_press(Message::Cmd(Command::AddEffect { kind, index: None })),
                    );
                }
                p = p.popup(menu_box(col.width(Length::Fixed(320.0)).into()));
            }
            p
        };
        let bypass = widget::tooltip(
            pill(
                "BYPASS".into(),
                st.config.bypass.then_some(T::BYPASS),
                Message::Cmd(Command::Bypass { on: Some(!st.config.bypass) }),
            ),
            text::caption("Skip every effect: the virtual microphone gets your raw voice"),
            widget::tooltip::Position::Bottom,
        );
        let about = {
            let b = button::text("About").on_press(Message::Popup(Some(Popup::About)));
            let mut p = popover(b).position(popover::Position::Bottom).on_close(Message::Popup(None));
            if self.popup == Some(Popup::About) {
                let col = widget::column::with_capacity(4)
                    .spacing(6)
                    .push(text::heading(format!("EasyPeasyEffects {}", env!("CARGO_PKG_VERSION"))))
                    .push(text::caption("Cleans your microphone, never touches your other streams."))
                    .push(button::text("Open GitHub").on_press(Message::Open(REPO_URL)))
                    .push(button::text("Report an issue").on_press(Message::Open(ISSUE_URL)));
                p = p.popup(menu_box(col.width(Length::Fixed(260.0)).into()));
            }
            p
        };
        vec![presets.into(), add.into(), bypass.into(), about.into()]
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        let (dot, label) = match (self.connected, &self.snap) {
            (true, Some(s)) => (T::METER_LOW, format!("PipeWire {}", s.pipewire_version)),
            _ => (T::METER_MID, self.status.clone()),
        };
        let mut items: Vec<Element<'_, Message>> = vec![];
        if let Some(e) = &self.error {
            items.push(colored(text::caption(format!("⚠ {e}")).into(), T::ERROR));
        }
        if self.connected {
            items.push(
                widget::tooltip(
                    button::text("Stop engine").on_press(Message::Cmd(Command::Quit)),
                    text::caption("Stops the daemon: the virtual microphone disappears until it is started again"),
                    widget::tooltip::Position::Bottom,
                )
                .into(),
            );
        }
        items.push(
            widget::row::with_capacity(2)
                .spacing(6)
                .align_y(Alignment::Center)
                .push(dot_widget(dot, 8.0))
                .push(text::caption(label))
                .into(),
        );
        items
    }

    fn view(&self) -> Element<'_, Message> {
        let Some(st) = &self.snap else {
            return container(
                widget::column::with_capacity(2)
                    .spacing(8)
                    .align_x(Alignment::Center)
                    .push(text::title4("Waking the audio engine up…"))
                    .push(text::caption(&self.status)),
            )
            .center(Length::Fill)
            .into();
        };
        let mut chain = widget::column::with_capacity(st.config.effects.len() + 2).spacing(10);
        chain = chain.push(text::caption_heading("EFFECTS — applied top to bottom"));
        if st.config.effects.is_empty() {
            chain = chain.push(card(
                text::body("No effect: your voice goes through untouched. Use + Add effect or pick a preset.").into(),
                None,
            ));
        }
        for (i, e) in st.config.effects.iter().enumerate() {
            chain = chain.push(self.effect_card(st, i, e));
        }
        let body = widget::column::with_capacity(2).spacing(14).push(self.device_card(st)).push(chain);
        widget::scrollable(container(body).padding(12).width(Length::Fill)).height(Length::Fill).into()
    }
}

impl App {
    fn presets_menu<'a>(&'a self, st: &'a Snapshot) -> Element<'a, Message> {
        let mut col = widget::column::with_capacity(st.presets.len() + 5).spacing(4);
        for p in &st.presets {
            let current = st.config.preset.as_deref() == Some(&p.name);
            let load = button::text(if current { format!("● {}", p.name) } else { p.name.clone() })
                .on_press(Message::Cmd(Command::LoadPreset { name: p.name.clone() }))
                .width(Length::Fill);
            let mut row = widget::row::with_capacity(2).spacing(4).align_y(Alignment::Center).push(load);
            if p.builtin {
                row = row.push(text::caption("built-in"));
            } else {
                row = row.push(
                    button::destructive("Delete")
                        .on_press(Message::Cmd(Command::DeletePreset { name: p.name.clone() })),
                );
            }
            col = col.push(row);
        }
        let name = widget::text_input("New preset name", &self.preset_name)
            .on_input(Message::PresetName)
            .on_submit(|_| Message::SavePreset);
        let save = button::suggested("Save current chain")
            .on_press_maybe((!self.preset_name.trim().is_empty()).then_some(Message::SavePreset));
        col.push(widget::divider::horizontal::light())
            .push(name)
            .push(save)
            .push(text::caption("A preset keeps the effects and gains, not the devices."))
            .width(Length::Fixed(300.0))
            .into()
    }

    fn device_card<'a>(&'a self, st: &'a Snapshot) -> Element<'a, Message> {
        let cfg = &st.config;

        // Micro lu : défaut du système, puis chaque source sauf notre propre micro virtuel.
        let default_label = match st.input_resolved.as_deref().and_then(|n| describe(st, n)) {
            Some(d) => format!("System default ({d})"),
            None => "System default".to_string(),
        };
        let mut labels = vec![default_label];
        let mut names: Vec<Option<String>> = vec![None];
        for d in st.devices.iter().filter(|d| d.capture && d.name != st.source_name) {
            labels.push(d.description.clone());
            names.push(Some(d.name.clone()));
        }
        let selected = picked(&mut labels, &mut names, cfg.input.as_ref());
        // Choisi par un autre logiciel (VeeMeeter) : affiché, pas modifiable ici.
        let input: Element<'a, Message> = match &st.managed_by {
            Some(by) => widget::column::with_capacity(2)
                .spacing(2)
                .push(text::body(selected.map(|i| labels[i].clone()).unwrap_or_default()))
                .push(colored(text::caption(format!("Picked by {by}")).into(), T::VOICE))
                .into(),
            None => widget::dropdown(labels, selected, move |i| {
                Message::Cmd(Command::SetInput { device: names[i].clone() })
            })
            .width(Length::Fill)
            .into(),
        };

        // Sortie qui reçoit aussi la voix traitée.
        let mut labels = vec!["Nowhere (virtual microphone only)".to_string()];
        let mut names: Vec<Option<String>> = vec![None];
        for d in st.devices.iter().filter(|d| !d.capture) {
            labels.push(d.description.clone());
            names.push(Some(d.name.clone()));
        }
        let selected = picked(&mut labels, &mut names, cfg.target.as_ref());
        let target =
            widget::dropdown(labels, selected, move |i| Message::Cmd(Command::SetTarget { sink: names[i].clone() }))
                .width(Length::Fill);

        let name = widget::text_input("Virtual microphone name", self.name_edit.as_deref().unwrap_or(&cfg.name))
            .on_input(Message::NameInput)
            .on_submit(|_| Message::NameSubmit)
            .on_unfocus(Message::NameSubmit)
            .width(Length::Fill);

        let field = |label: &'static str, w: Element<'a, Message>| -> Element<'a, Message> {
            widget::column::with_capacity(2)
                .spacing(4)
                .push(text::caption_heading(label))
                .push(w)
                .width(Length::Fill)
                .into()
        };
        let pickers = widget::row::with_capacity(3)
            .spacing(12)
            .push(field("MICROPHONE", input))
            .push(field("ALSO PLAY ON", target.into()))
            .push(field("VIRTUAL MICROPHONE", name.into()));

        let status: Element<'a, Message> = if !st.input_online {
            colored(text::caption("Microphone not found: plug it in or pick another one").into(), T::ERROR)
        } else if cfg.target.is_some() && !st.target_online {
            colored(text::caption("The output is not available right now").into(), T::METER_MID)
        } else if st.running {
            colored(text::caption(format!("Live · {:.1} ms latency", st.latency_ms)).into(), T::MINT)
        } else {
            colored(text::caption("starting…").into(), T::METER_MID)
        };

        let meters = widget::row::with_capacity(2)
            .spacing(24)
            .push(self.gain_row("IN", "input", self.input_meter, false))
            .push(self.gain_row("OUT", "output", self.output_meter, cfg.bypass));
        card(widget::column::with_capacity(3).spacing(12).push(pickers).push(meters).push(status).into(), None)
    }

    fn gain_row<'a>(&'a self, tag: &'static str, name: &'static str, m: MeterView, dim: bool) -> Element<'a, Message> {
        let db = self.value(GAIN, name);
        let meter =
            canvas(HMeter { level: m.level, peak: m.peak, dim }).width(Length::Fill).height(Length::Fixed(10.0));
        let slider = self.slider(GAIN, name, MIN_GAIN_DB, MAX_GAIN_DB, 0.5, db);
        widget::column::with_capacity(2)
            .spacing(6)
            .push(meter)
            .push(
                widget::row::with_capacity(3)
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(container(text::caption_heading(tag)).width(Length::Fixed(32.0)))
                    .push(slider)
                    .push(container(text::monotext(format!("{db:+.1} dB"))).width(Length::Fixed(VALUE_W))),
            )
            .width(Length::Fill)
            .into()
    }

    /// Curseur horizontal relié à `(id, name)`, molette comprise.
    fn slider<'a>(&'a self, id: &str, name: &str, min: f32, max: f32, step: f32, v: f32) -> Element<'a, Message> {
        let (a, b) = (id.to_string(), name.to_string());
        let s = widget::slider(min..=max, v.clamp(min, max), move |v| Message::Param(a.clone(), b.clone(), v))
            .step(step)
            .on_release(Message::ParamDone(id.to_string(), name.to_string()))
            .width(Length::Fill);
        let (wi, wn) = (id.to_string(), name.to_string());
        widget::mouse_area(s).on_scroll(move |d| Message::Wheel(wi.clone(), wn.clone(), d)).into()
    }

    fn effect_card<'a>(&'a self, st: &'a Snapshot, i: usize, e: &'a Effect) -> Element<'a, Message> {
        let kind = e.kind();
        let id = e.id.clone();
        let toggle = widget::toggler(e.enabled)
            .on_toggle(move |on| Message::Cmd(Command::Enable { id: id.clone(), on: Some(on) }));

        let mut menu = popover(pill("•••".into(), None, Message::Popup(Some(Popup::Effect(e.id.clone())))))
            .position(popover::Position::Bottom)
            .on_close(Message::Popup(None));
        if self.popup == Some(Popup::Effect(e.id.clone())) {
            let last = st.config.effects.len().saturating_sub(1);
            let up = (i > 0).then(|| Message::Cmd(Command::MoveEffect { id: e.id.clone(), delta: -1 }));
            let down = (i < last).then(|| Message::Cmd(Command::MoveEffect { id: e.id.clone(), delta: 1 }));
            let col = widget::column::with_capacity(5)
                .spacing(4)
                .push(button::text("Move up").on_press_maybe(up).width(Length::Fill))
                .push(button::text("Move down").on_press_maybe(down).width(Length::Fill))
                .push(
                    button::text("Reset settings")
                        .on_press(Message::Cmd(Command::ResetEffect { id: e.id.clone() }))
                        .width(Length::Fill),
                )
                .push(widget::divider::horizontal::light())
                .push(button::destructive("Remove").on_press(Message::Cmd(Command::RemoveEffect { id: e.id.clone() })));
            menu = menu.popup(menu_box(col.width(Length::Fixed(180.0)).into()));
        }

        let live = e.enabled && !st.config.bypass;
        let header = widget::row::with_capacity(6)
            .spacing(10)
            .align_y(Alignment::Center)
            .push(toggle)
            .push(text::heading(kind.label()))
            .push(text::caption(kind.blurb()))
            .push(widget::space::horizontal())
            .push(self.activity_view(e, live))
            .push(menu);

        let mut col = widget::column::with_capacity(8).spacing(8).push(header);
        if let Params::Equalizer { bands } = &e.params {
            col = col.push(self.equalizer(e, bands, live));
        } else {
            for s in e.params.specs() {
                let v = self.value(&e.id, &s.name);
                col = col.push(
                    widget::row::with_capacity(3)
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .push(container(text::body(s.label.clone())).width(Length::Fixed(LABEL_W)))
                        .push(self.slider(&e.id, &s.name, s.min, s.max, s.step, v))
                        .push(container(text::monotext(fmt_value(s.unit, v))).width(Length::Fixed(VALUE_W))),
                );
            }
        }
        card(col.into(), live.then_some(T::MINT))
    }

    /// Activité de l'effet : réduction (orange), gain (bleu) ou voix (vert).
    fn activity_view<'a>(&'a self, e: &'a Effect, live: bool) -> Element<'a, Message> {
        let a = if live { self.activity.get(&e.id).copied().unwrap_or(0.0) } else { 0.0 };
        let (frac, color, label) = match e.kind().activity() {
            Activity::Reduction => {
                ((a / 24.0).clamp(0.0, 1.0), T::REDUCE, format!("−{:.1} dB", a.max(0.0)).replace("−0.0", "0.0"))
            }
            Activity::Gain => ((a.abs() / 24.0).clamp(0.0, 1.0), T::VOICE, format!("{a:+.1} dB")),
            Activity::Voice => (a.clamp(0.0, 1.0), T::MINT, format!("voice {:.0} %", a * 100.0)),
            Activity::None => return widget::space().into(),
        };
        widget::row::with_capacity(2)
            .spacing(6)
            .align_y(Alignment::Center)
            .push(canvas(Bar { frac, color }).width(Length::Fixed(90.0)).height(Length::Fixed(6.0)))
            .push(container(text::caption(label)).width(Length::Fixed(74.0)))
            .into()
    }

    fn equalizer<'a>(&'a self, e: &'a Effect, bands: &'a [Band], live: bool) -> Element<'a, Message> {
        // Courbe et curseurs avec les valeurs en cours de glissé.
        let shown: Vec<Band> = bands
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let n = i + 1;
                Band {
                    kind: b.kind,
                    freq: self.value(&e.id, &format!("b{n}.freq")),
                    gain_db: self.value(&e.id, &format!("b{n}.gain")),
                    q: self.value(&e.id, &format!("b{n}.q")),
                }
            })
            .collect();
        let mut col = widget::column::with_capacity(bands.len() + 2)
            .spacing(6)
            .push(canvas(EqCurve { bands: shown.clone(), live }).width(Length::Fill).height(Length::Fixed(120.0)));
        let kinds: Vec<String> = BandKind::ALL.iter().map(|k| k.label().to_string()).collect();
        for (i, b) in shown.iter().enumerate() {
            let n = i + 1;
            let fname = format!("b{n}.freq");
            let kind_id = e.id.clone();
            let kind = widget::dropdown(kinds.clone(), BandKind::ALL.iter().position(|k| *k == b.kind), move |k| {
                Message::Cmd(Command::SetParam { id: kind_id.clone(), param: format!("b{n}.kind"), value: k as f32 })
            })
            .width(Length::Fixed(120.0));
            // Fréquence sur une échelle logarithmique (0..1 ↔ 20 Hz..20 kHz).
            let (fa, fb) = (e.id.clone(), fname.clone());
            let freq = widget::slider(0.0..=1.0, freq_to_pos(b.freq), move |t| {
                Message::Param(fa.clone(), fb.clone(), pos_to_freq(t).round())
            })
            .step(0.001f32)
            .on_release(Message::ParamDone(e.id.clone(), fname.clone()))
            .width(Length::Fill);
            let (wi, wn) = (e.id.clone(), fname.clone());
            let freq = widget::mouse_area(freq).on_scroll(move |d| Message::Wheel(wi.clone(), wn.clone(), d));
            let mut row = widget::row::with_capacity(9)
                .spacing(8)
                .align_y(Alignment::Center)
                .push(kind)
                .push(container(freq).width(Length::FillPortion(3)))
                .push(container(text::monotext(fmt_freq(b.freq))).width(Length::Fixed(VALUE_W)));
            if b.kind.has_gain() {
                row = row
                    .push(
                        container(self.slider(&e.id, &format!("b{n}.gain"), -24.0, 24.0, 0.5, b.gain_db))
                            .width(Length::FillPortion(2)),
                    )
                    .push(container(text::monotext(format!("{:+.1} dB", b.gain_db))).width(Length::Fixed(VALUE_W)));
            } else {
                row = row
                    .push(widget::space().width(Length::FillPortion(2)))
                    .push(widget::space().width(Length::Fixed(VALUE_W)));
            }
            row = row
                .push(text::caption("Q"))
                .push(
                    container(self.slider(&e.id, &format!("b{n}.q"), 0.1, 10.0, 0.01, b.q))
                        .width(Length::FillPortion(1)),
                )
                .push(container(text::monotext(format!("{:.2}", b.q))).width(Length::Fixed(44.0)))
                .push(pill("✕".into(), None, Message::Cmd(Command::RemoveBand { id: e.id.clone(), band: n })));
            col = col.push(row);
        }
        col.push(
            button::text("+ Add band")
                .on_press_maybe((bands.len() < MAX_BANDS).then(|| Message::Cmd(Command::AddBand { id: e.id.clone() }))),
        )
        .into()
    }
}

/// Description d'un périphérique d'après son nom de nœud.
fn describe<'a>(st: &'a Snapshot, name: &str) -> Option<&'a str> {
    st.devices.iter().find(|d| d.name == name).map(|d| d.description.as_str())
}

/// Index de `current` dans la liste ; un périphérique absent reste affiché, sélectionné.
fn picked(labels: &mut Vec<String>, names: &mut Vec<Option<String>>, current: Option<&String>) -> Option<usize> {
    match current {
        None => Some(0),
        Some(dev) => names.iter().position(|n| n.as_ref() == Some(dev)).or_else(|| {
            labels.push(format!("{dev} (unplugged)"));
            names.push(Some(dev.clone()));
            Some(labels.len() - 1)
        }),
    }
}

fn fmt_value(unit: &str, v: f32) -> String {
    match unit {
        "%" => format!("{:.0} %", v * 100.0),
        "dB" => format!("{v:+.1} dB"),
        ":1" => format!("{v:.1}:1"),
        "ms" if v < 10.0 => format!("{v:.1} ms"),
        "ms" => format!("{v:.0} ms"),
        "s" => format!("{v:.1} s"),
        "st" => format!("{v:+.1} st"),
        _ => format!("{v:.2}"),
    }
}

fn fmt_freq(f: f32) -> String {
    if f >= 1000.0 { format!("{:.1} kHz", f / 1000.0) } else { format!("{f:.0} Hz") }
}

fn freq_to_pos(f: f32) -> f32 {
    ((f.clamp(FREQ_MIN, FREQ_MAX) / FREQ_MIN).ln() / (FREQ_MAX / FREQ_MIN).ln()).clamp(0.0, 1.0)
}

fn pos_to_freq(t: f32) -> f32 {
    FREQ_MIN * (FREQ_MAX / FREQ_MIN).powf(t.clamp(0.0, 1.0))
}

fn snap(v: f32, step: f32) -> f32 {
    if step > 0.0 { (v / step).round() * step } else { v }
}

/// Une valeur posée à la molette prévaut 600 ms (le temps de l'écho du daemon).
fn fresh(at: Instant) -> bool {
    at.elapsed() < Duration::from_millis(600)
}

/// Crans de molette (souris), ou défilement en pixels ramené en crans (pavé tactile).
fn wheel_notches(delta: mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y,
        mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
    }
}

/// Ouvre une adresse dans le navigateur, sans attendre.
fn open_url(url: &str) {
    use std::process::{Command as Proc, Stdio};
    match Proc::new("xdg-open").arg(url).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
        Err(e) => log::warn!("cannot open {url}: {e}"),
    }
}

/// Carte aux couleurs du thème, bordure de marque si `accent`.
fn card<'a>(content: Element<'a, Message>, accent: Option<Color>) -> Element<'a, Message> {
    container(content)
        .padding(12)
        .width(Length::Fill)
        .style(move |theme: &cosmic::Theme| {
            let c = theme.cosmic();
            container::Style {
                background: Some(Background::Color(c.primary(false).base.into())),
                text_color: Some(c.primary(false).on.into()),
                border: Border {
                    radius: c.corner_radii.radius_m.into(),
                    width: 1.5,
                    color: accent.unwrap_or_else(|| c.primary(false).divider.into()),
                },
                ..Default::default()
            }
        })
        .into()
}

/// Bouton à aplat de couleur de marque quand il est « allumé », sinon aux
/// couleurs des boutons du thème système.
fn pill<'a>(label: String, lit: Option<Color>, on_press: Message) -> button::Button<'a, Message> {
    let style = move |hovered: bool| {
        move |_focused: bool, theme: &cosmic::Theme| {
            let c = theme.cosmic();
            let (bg, fg) = match lit {
                Some(color) => (color, T::ON_ACCENT),
                None => (Color::from(c.button.base), Color::from(c.button.on)),
            };
            let bg = if hovered { Color { a: bg.a * 0.85, ..bg } } else { bg };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: Some(fg),
                border_radius: c.corner_radii.radius_s.into(),
                ..button::Style::new()
            }
        }
    };
    button::custom(text::caption_heading(label)).padding([4, 8]).on_press(on_press).class(
        cosmic::theme::Button::Custom {
            active: Box::new(style(false)),
            hovered: Box::new(style(true)),
            pressed: Box::new(style(false)),
            disabled: Box::new(|_theme| button::Style::new()),
        },
    )
}

fn dot_widget<'a>(color: Color, size: f32) -> Element<'a, Message> {
    container(widget::space())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme: &cosmic::Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border { radius: (size / 2.0).into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

/// Contenu d'une couleur donnée (le style de conteneur colore son texte).
fn colored<'a>(content: Element<'a, Message>, color: Color) -> Element<'a, Message> {
    container(content)
        .style(move |_theme: &cosmic::Theme| container::Style { text_color: Some(color), ..Default::default() })
        .into()
}

/// Fond des popups, aux couleurs du thème.
fn menu_box<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(content).padding(12).class(cosmic::theme::Container::Dropdown).into()
}

/// VU-mètre horizontal : vert / jaune (≥ −12 dB) / rouge (≥ −3 dB), trait de crête.
struct HMeter {
    level: f32,
    peak: f32,
    dim: bool,
}

impl canvas::Program<Message, cosmic::Theme, cosmic::Renderer> for HMeter {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &cosmic::Renderer,
        theme: &cosmic::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry<cosmic::Renderer>> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let x_of = |v: f32| v.clamp(0.0, 1.0) * w;
        f.fill(&canvas::Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), 3.0.into()), T::METER_BG);
        let segs = [
            (0.0, meter_pos_db(-12.0), T::METER_LOW),
            (meter_pos_db(-12.0), meter_pos_db(-3.0), T::METER_MID),
            (meter_pos_db(-3.0), 1.0, T::METER_HIGH),
        ];
        for (lo, hi, color) in segs {
            let top = self.level.min(hi);
            if top > lo {
                let color = if self.dim { T::dim(color) } else { color };
                f.fill_rectangle(Point::new(x_of(lo), 0.0), Size::new(x_of(top) - x_of(lo), h), color);
            }
        }
        let ink: Color = theme.cosmic().background(false).on.into();
        if self.peak > 0.01 {
            f.fill_rectangle(Point::new(x_of(self.peak) - 1.0, 0.0), Size::new(2.0, h), ink);
        }
        vec![f.into_geometry()]
    }
}

/// Barre d'activité d'un effet.
struct Bar {
    frac: f32,
    color: Color,
}

impl canvas::Program<Message, cosmic::Theme, cosmic::Renderer> for Bar {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &cosmic::Renderer,
        _theme: &cosmic::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry<cosmic::Renderer>> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let r = bounds.height / 2.0;
        f.fill(&canvas::Path::rounded_rectangle(Point::ORIGIN, bounds.size(), r.into()), T::METER_BG);
        if self.frac > 0.005 {
            let w = (self.frac * bounds.width).max(bounds.height);
            f.fill(&canvas::Path::rounded_rectangle(Point::ORIGIN, Size::new(w, bounds.height), r.into()), self.color);
        }
        vec![f.into_geometry()]
    }
}

/// Courbe de réponse de l'égaliseur (20 Hz–20 kHz, ±18 dB).
struct EqCurve {
    bands: Vec<Band>,
    live: bool,
}

const CURVE_DB: f32 = 18.0;

impl canvas::Program<Message, cosmic::Theme, cosmic::Renderer> for EqCurve {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &cosmic::Renderer,
        theme: &cosmic::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry<cosmic::Renderer>> {
        let mut f = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let ink: Color = theme.cosmic().background(false).on.into();
        let grid = Color { a: 0.15, ..ink };
        let x_of = |freq: f32| freq_to_pos(freq) * w;
        let y_of = |db: f32| h / 2.0 - (db / CURVE_DB).clamp(-1.0, 1.0) * (h / 2.0 - 2.0);
        f.fill(&canvas::Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), 6.0.into()), Color { a: 0.06, ..ink });
        for freq in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
            f.fill_rectangle(Point::new(x_of(freq), 0.0), Size::new(1.0, h), grid);
        }
        for db in [-12.0, -6.0, 6.0, 12.0] {
            f.fill_rectangle(Point::new(0.0, y_of(db)), Size::new(w, 1.0), grid);
        }
        f.fill_rectangle(Point::new(0.0, y_of(0.0)), Size::new(w, 1.0), Color { a: 0.35, ..ink });

        let rate = RATE as f32;
        let filters: Vec<Biquad> = self.bands.iter().map(|b| Biquad::design(b, rate)).collect();
        let steps = (w as usize).clamp(32, 400);
        let curve = canvas::Path::new(|p| {
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let mag: f32 = filters.iter().map(|b| b.magnitude(pos_to_freq(t), rate)).product();
                let pt = Point::new(t * w, y_of(linear_to_db(mag)));
                if i == 0 { p.move_to(pt) } else { p.line_to(pt) }
            }
        });
        let color = if self.live { T::MINT } else { T::dim(T::MINT) };
        f.stroke(&curve, canvas::Stroke::default().with_color(color).with_width(2.0));
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freq_scale_roundtrips() {
        for f in [20.0, 80.0, 1000.0, 12_345.0, 20_000.0] {
            assert!((pos_to_freq(freq_to_pos(f)) - f).abs() / f < 1e-3, "{f}");
        }
        assert_eq!(freq_to_pos(1.0), 0.0);
    }

    #[test]
    fn values_format() {
        assert_eq!(fmt_value("%", 0.5), "50 %");
        assert_eq!(fmt_value("dB", -3.0), "-3.0 dB");
        assert_eq!(fmt_value(":1", 4.0), "4.0:1");
        assert_eq!(fmt_freq(4000.0), "4.0 kHz");
        assert_eq!(snap(0.26, 0.5), 0.5);
    }

    #[test]
    fn missing_device_stays_selected() {
        let mut labels = vec!["Default".to_string()];
        let mut names = vec![None];
        assert_eq!(picked(&mut labels, &mut names, Some(&"usb-mic".to_string())), Some(1));
        assert!(labels[1].contains("unplugged"));
    }
}
