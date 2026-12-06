//! DJ controllers: the MIDI ports (`midir`: CoreMIDI, WinMM, ALSA) and the [`Hub`] that
//! turns what each controller sends into actions and jog-wheel commands, keeps its lights
//! in step and learns new controls.
//!
//! The rules themselves (mappings, the translator, the platter, the learner) live in
//! `mixit-core::midi`, so they stay wasm-safe. The hub has no ports either, so it is
//! tested here with plain bytes; [`Ports`] is the only part that touches the system.

use std::collections::HashMap;

use mixit_core::DeckId;
use mixit_core::actions::{ActionKind, ActionSpec};
use mixit_core::midi::{
    Binding, Input, Learned, Learner, Mapping, Out, Platter, PlatterOut, Src, Target, Translator, parse,
};
use mixit_engine::actions::ActionInput;
use mixit_engine::{Command, DeckCommand, DeckTelemetry};
use serde::{Deserialize, Serialize};

/// How long a control must stay still before learning settles on what it is, in seconds.
pub const LEARN_QUIET: f64 = 0.5;

/// The engine's form of an action input.
pub fn engine_input(i: Input) -> ActionInput {
    match i {
        Input::Press => ActionInput::Press,
        Input::Release => ActionInput::Release,
        Input::Value(v) => ActionInput::Value(v),
        Input::Set(b) => ActionInput::Set(b),
        Input::Choice(c) => ActionInput::Choice(c),
    }
}

/// What the hub asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum HubOut {
    /// A registry action, for the app to route (to the engine, or to the UI for `app.*`).
    Action { id: String, input: Input },
    /// A jog wheel's scratch or bend, straight to the engine ([`jog_command`]).
    Jog { deck: usize, out: PlatterOut },
    /// Bytes for a controller (lights, the hello, the keep-alive).
    Send { device: u64, bytes: Vec<u8> },
    /// A control was learned; [`Hub::learned`] now has it, to be saved.
    Learned { device: u64, binding: Binding },
}

/// A connected controller, as the settings show it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub port: String,
    /// The mapping's name (the port's own name for a controller MixIt does not know).
    pub name: String,
    /// A built-in or saved mapping matched the port.
    pub known: bool,
    pub controls: usize,
    pub lights: usize,
    /// Controls taught by moving them, as `"note 1 0x0B"` → action.
    pub learned: Vec<LearnedControl>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LearnedControl {
    pub control: String,
    pub action: String,
}

struct Device {
    id: u64,
    port: String,
    known: bool,
    base: Mapping,
    translator: Translator,
    platters: Vec<Platter>,
    /// Last value sent to each light.
    lit: HashMap<Src, u8>,
    next_keepalive: f64,
}

struct Learning {
    target: Target,
    shift: Option<bool>,
    device: Option<u64>,
    learner: Learner,
    last: f64,
}

/// Every connected controller.
pub struct Hub {
    registry: Vec<ActionSpec>,
    decks: usize,
    mappings: Vec<Mapping>,
    learned: HashMap<String, Vec<Binding>>,
    devices: Vec<Device>,
    learning: Option<Learning>,
}

impl Hub {
    /// `mappings` are the ones MixIt knows (built in, or files the person added);
    /// `learned` are the controls taught by moving them, per mapping name.
    pub fn new(
        registry: Vec<ActionSpec>,
        decks: usize,
        mappings: Vec<Mapping>,
        learned: HashMap<String, Vec<Binding>>,
    ) -> Hub {
        Hub { registry, decks, mappings, learned, devices: vec![], learning: None }
    }

    /// A controller showed up on `port`. Returns its hello messages.
    pub fn attach(&mut self, id: u64, port: &str, now: f64) -> Vec<HubOut> {
        self.detach(id);
        let found = self.mappings.iter().find(|m| m.matches_port(port)).cloned();
        let known = found.is_some();
        let base = found.unwrap_or_else(|| Mapping::empty(port));
        let mapping = base.with_learned(self.learned.get(&base.name).map(Vec::as_slice).unwrap_or(&[]));
        let ticks = mapping.jog_ticks;
        let out = mapping.hello.iter().map(|b| HubOut::Send { device: id, bytes: b.clone() }).collect();
        self.devices.push(Device {
            id,
            port: port.to_string(),
            known: known || self.learned.get(&base.name).is_some_and(|l| !l.is_empty()),
            base,
            translator: Translator::new(mapping, &self.registry),
            platters: (0..self.decks).map(|_| Platter::new(ticks)).collect(),
            lit: HashMap::new(),
            next_keepalive: now,
        });
        out
    }

    /// The controller on `id` went away. Returns what lets go of its decks (a scratch
    /// held when the cable came out ends).
    pub fn detach(&mut self, id: u64) -> Vec<HubOut> {
        let mut out = vec![];
        if let Some(i) = self.devices.iter().position(|d| d.id == id) {
            let d = self.devices.remove(i);
            for (deck, p) in d.platters.iter().enumerate() {
                if p.scratching() {
                    out.push(HubOut::Jog { deck, out: PlatterOut::ScratchEnd });
                }
                out.push(HubOut::Jog { deck, out: PlatterOut::Nudge(0.0) });
            }
        }
        if self.learning.as_ref().is_some_and(|l| l.device == Some(id)) {
            self.learning = None;
        }
        out
    }

    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.devices
            .iter()
            .map(|d| DeviceInfo {
                port: d.port.clone(),
                name: d.base.name.clone(),
                known: d.known,
                controls: d.translator.mapping().controls.len(),
                lights: d.translator.mapping().lights.len(),
                learned: self
                    .learned
                    .get(&d.base.name)
                    .map(|l| {
                        l.iter()
                            .map(|b| LearnedControl { control: b.src.to_string(), action: b.target.to_string() })
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// The connected controllers' ids and ports.
    pub fn device_ids(&self) -> Vec<(u64, String)> {
        self.devices.iter().map(|d| (d.id, d.port.clone())).collect()
    }

    /// The mapping name of controller `id`.
    pub fn device_name(&self, id: u64) -> Option<String> {
        self.devices.iter().find(|d| d.id == id).map(|d| d.base.name.clone())
    }

    /// Replaces the mappings MixIt knows; controllers connected from now on use them.
    pub fn set_mappings(&mut self, mappings: Vec<Mapping>) {
        self.mappings = mappings;
    }

    pub fn learned(&self) -> &HashMap<String, Vec<Binding>> {
        &self.learned
    }

    /// Bytes from controller `id` at `now` (seconds). `playing` says which decks play.
    pub fn input(&mut self, id: u64, bytes: &[u8], now: f64, playing: &[bool]) -> Vec<HubOut> {
        let Some(msg) = parse(bytes) else { return vec![] };
        if let Some(l) = self.learning.as_mut()
            && l.device.is_none_or(|d| d == id)
        {
            l.device = Some(id);
            l.learner.feed(msg);
            l.last = now;
            return vec![];
        }
        let Some(dev) = self.devices.iter_mut().find(|d| d.id == id) else { return vec![] };
        let mut out = vec![];
        for o in dev.translator.input(msg) {
            match o {
                Out::Action { id, input } => out.push(HubOut::Action { id, input }),
                Out::Jog { deck, event } => {
                    let Some(p) = dev.platters.get_mut(deck) else { continue };
                    let on = playing.get(deck).copied().unwrap_or(false);
                    out.extend(p.event(event, now, on).into_iter().map(|o| HubOut::Jog { deck, out: o }));
                }
            }
        }
        out
    }

    /// Call every 4 ms or so: smooths the jog wheels, keeps controllers awake and
    /// finishes learning a control once it has been still for a moment.
    pub fn tick(&mut self, now: f64) -> Vec<HubOut> {
        let mut out = vec![];
        for dev in &mut self.devices {
            for (deck, p) in dev.platters.iter_mut().enumerate() {
                out.extend(p.tick(now).into_iter().map(|o| HubOut::Jog { deck, out: o }));
            }
            if let Some(k) = &dev.base.keepalive
                && now >= dev.next_keepalive
            {
                out.push(HubOut::Send { device: dev.id, bytes: k.bytes.clone() });
                dev.next_keepalive = now + k.every_ms.max(20) as f64 / 1000.0;
            }
        }
        let done = self.learning.as_ref().is_some_and(|l| l.learner.has_input() && now - l.last >= LEARN_QUIET);
        if done && let Some(l) = self.learning.take() {
            let (Some(device), Some(learned)) = (l.device, l.learner.finish()) else { return out };
            let binding = self.binding(learned, l.target, l.shift);
            if let Some(name) = self.devices.iter().find(|d| d.id == device).map(|d| d.base.name.clone()) {
                let list = self.learned.entry(name.clone()).or_default();
                list.retain(|b| b.src != binding.src && !(b.target == binding.target && b.shift == binding.shift));
                list.push(binding.clone());
                self.rebuild(&name);
            }
            out.push(HubOut::Learned { device, binding });
        }
        out
    }

    /// What a learned control does: a button on a knob puts the knob back to its
    /// default (the middle of an EQ), a button on a choice picks the first option.
    fn binding(&self, l: Learned, target: Target, shift: Option<bool>) -> Binding {
        let mut b = Binding::new(l.src, target);
        b.lsb = l.lsb;
        b.rel = l.rel;
        b.shift = shift;
        if l.button
            && let Target::Action(id) = &b.target
        {
            match self.registry.iter().find(|a| &a.id == id).map(|a| &a.kind) {
                Some(ActionKind::Continuous { spec }) => b.value = Some(spec.default as f64),
                Some(ActionKind::Choice { default, .. }) => b.value = Some(*default as f64),
                _ => {}
            }
        }
        b
    }

    fn rebuild(&mut self, name: &str) {
        let learned = self.learned.get(name).cloned().unwrap_or_default();
        for dev in self.devices.iter_mut().filter(|d| d.base.name == name) {
            dev.translator = Translator::new(dev.base.with_learned(&learned), &self.registry);
            dev.known = dev.known || !learned.is_empty();
        }
    }

    /// Starts learning: the next control moved on any controller drives `target` (a
    /// registry action, `jog.A`, `jog.A.touch`, `jog.A.bend`, `jog.A.search`, `shift` or
    /// `step:<up>:<down>`). `shift` limits it to while Shift is held or not.
    pub fn learn(&mut self, target: &str, shift: Option<bool>) -> Result<(), String> {
        let t: Target = target.parse()?;
        let known = |id: &str| self.registry.iter().any(|a| a.id == id);
        match &t {
            Target::Action(id) if !known(id) => return Err(format!("MixIt has no control called {id}")),
            Target::Step { up, down } if !known(up) || !known(down) => {
                return Err(format!("MixIt has no control called {up} or {down}"));
            }
            Target::Jog { deck, .. } if *deck >= self.decks => return Err(format!("no deck for {target}")),
            _ => {}
        }
        self.learning = Some(Learning { target: t, shift, device: None, learner: Learner::default(), last: 0.0 });
        Ok(())
    }

    pub fn cancel_learn(&mut self) {
        self.learning = None;
    }

    /// The target being learned, if any.
    pub fn learning(&self) -> Option<String> {
        self.learning.as_ref().map(|l| l.target.to_string())
    }

    /// Forgets one learned control (`control` as `"note 1 0x0B"`), or all of them, on
    /// the mapping called `name`.
    pub fn forget(&mut self, name: &str, control: Option<&str>) -> Result<(), String> {
        let src: Option<Src> = control.map(str::parse).transpose()?;
        if let Some(list) = self.learned.get_mut(name) {
            list.retain(|b| src.is_some_and(|s| s != b.src));
            if list.is_empty() {
                self.learned.remove(name);
            }
        }
        self.rebuild(name);
        let still_known = self.mappings.iter().any(|m| m.name == name);
        for dev in self.devices.iter_mut().filter(|d| d.base.name == name) {
            dev.known = still_known || self.learned.contains_key(name);
        }
        Ok(())
    }

    /// The light messages that changed, with each light's state level from `level`
    /// (0 … 1, see [`light_level`]). `force` sends them all (after a controller connects).
    pub fn lights(&mut self, level: &dyn Fn(&str) -> f32, force: bool) -> Vec<HubOut> {
        let mut out = vec![];
        for dev in &mut self.devices {
            for l in &dev.translator.mapping().lights {
                let bytes = l.message(level(&l.state));
                if force || dev.lit.get(&l.dst) != Some(&bytes[2]) {
                    dev.lit.insert(l.dst, bytes[2]);
                    out.push(HubOut::Send { device: dev.id, bytes: bytes.to_vec() });
                }
            }
        }
        out
    }

    /// Turns every light off (when MixIt quits or the controller is let go).
    pub fn lights_off(&mut self, id: u64) -> Vec<HubOut> {
        let Some(dev) = self.devices.iter_mut().find(|d| d.id == id) else { return vec![] };
        dev.lit.clear();
        dev.translator
            .mapping()
            .lights
            .iter()
            .map(|l| HubOut::Send { device: id, bytes: l.dst.message(0).to_vec() })
            .collect()
    }

    /// Tells the encoders where a continuous control is now (moved on screen).
    pub fn observe(&mut self, id: &str, value: f64) {
        for dev in &mut self.devices {
            dev.translator.observe(id, value);
        }
    }
}

/// The engine command for a jog wheel's output.
pub fn jog_command(deck: usize, o: PlatterOut) -> Command {
    let c = match o {
        PlatterOut::ScratchStart => DeckCommand::ScratchStart,
        PlatterOut::ScratchSpeed(v) => DeckCommand::ScratchVelocity(v),
        PlatterOut::ScratchEnd => DeckCommand::ScratchEnd,
        PlatterOut::Nudge(n) => DeckCommand::Nudge(n),
    };
    Command::Deck(DeckId(deck as u8), c)
}

/// What the lights read, besides the engine's telemetry.
pub struct LightContext<'a> {
    pub decks: &'a [DeckTelemetry],
    pub sample_rate: u32,
    /// Hot cue slots set on each deck (bit n = slot n + 1).
    pub hot_cues: &'a [u16],
    /// Toggles the engine does not report (`mixer.A.cue`).
    pub toggle: &'a dyn Fn(&str) -> bool,
    /// Half-second blink, for a paused deck's Play and Cue.
    pub blink: bool,
}

/// How lit a light showing `state` is (0 … 1). Play is lit while playing and blinks
/// while paused; Cue is lit when paused on the cue point and blinks when paused
/// elsewhere, as on Pioneer gear.
pub fn light_level(state: &str, c: &LightContext) -> f32 {
    let p: Vec<&str> = state.split('.').collect();
    let deck = |l: &str| l.bytes().next().map(|b| b.wrapping_sub(b'A') as usize).filter(|&i| i < c.decks.len());
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    match p.as_slice() {
        ["mixer", _, "cue"] => on((c.toggle)(state)),
        ["deck", l, rest @ ..] => {
            let Some(i) = deck(l) else { return 0.0 };
            let t = &c.decks[i];
            match rest {
                ["playing"] => on(t.playing || (t.loaded && c.blink)),
                ["cue"] => {
                    let at_cue = (t.position - t.cue).abs() < c.sample_rate as f64 * 0.02;
                    on(t.loaded && !t.playing && (at_cue || c.blink))
                }
                ["sync"] => on(t.sync),
                ["master"] => on(t.master),
                ["keylock"] => on(t.keylock),
                ["slip"] => on(t.slip),
                ["reverse"] => on(t.reverse),
                ["loop"] => on(t.looping.active),
                ["loaded"] => on(t.loaded),
                ["beat"] => on(t.playing && t.beat.rem_euclid(1.0) < 0.2),
                ["meter"] => {
                    let peak = t.peak[0].max(t.peak[1]);
                    if peak <= 0.0 { 0.0 } else { ((20.0 * peak.log10() + 48.0) / 48.0).clamp(0.0, 1.0) }
                }
                ["hotcue", n] => {
                    let n: usize = n.parse().unwrap_or(0);
                    let mask = c.hot_cues.get(i).copied().unwrap_or(0);
                    on((1..=16).contains(&n) && mask & (1 << (n - 1)) != 0)
                }
                _ => 0.0,
            }
        }
        _ => 0.0,
    }
}

// ---------------------------------------------------------------------------- ports

/// Names the system gives ports that are not controllers.
fn skip_port(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("midi through") || n.starts_with("mixit")
}

struct Connection {
    name: String,
    _input: midir::MidiInputConnection<()>,
    output: Option<midir::MidiOutputConnection>,
}

/// The open MIDI ports. [`Ports::scan`] opens controllers as they are plugged in and
/// closes them when they go; what they send arrives through [`Ports::received`].
pub struct Ports {
    conns: HashMap<u64, Connection>,
    next_id: u64,
    tx: crossbeam_channel::Sender<(u64, Vec<u8>)>,
    rx: crossbeam_channel::Receiver<(u64, Vec<u8>)>,
    /// Ports that failed to open, so they are not retried every scan.
    failed: HashMap<String, String>,
    /// One client kept for listing ports, rather than a new one every second.
    scanner: Option<midir::MidiInput>,
}

/// What changed in a scan.
#[derive(Default, Debug)]
pub struct Scan {
    pub added: Vec<(u64, String)>,
    pub removed: Vec<u64>,
    /// Ports that would not open, with the reason (another app may have them).
    pub errors: Vec<(String, String)>,
}

impl Default for Ports {
    fn default() -> Self {
        Self::new()
    }
}

impl Ports {
    pub fn new() -> Ports {
        let (tx, rx) = crossbeam_channel::unbounded();
        Ports { conns: HashMap::new(), next_id: 1, tx, rx, failed: HashMap::new(), scanner: None }
    }

    /// The input ports the system lists now.
    pub fn input_names(&mut self) -> Vec<String> {
        if self.scanner.is_none() {
            self.scanner = midir::MidiInput::new("MixIt scan").ok();
        }
        let Some(mi) = &self.scanner else { return vec![] };
        mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).filter(|n| !skip_port(n)).collect()
    }

    /// Opens new controllers and closes the ones that went away.
    pub fn scan(&mut self, mappings: &[Mapping]) -> Scan {
        let mut scan = Scan::default();
        let names = self.input_names();
        let gone: Vec<u64> = self.conns.iter().filter(|(_, c)| !names.contains(&c.name)).map(|(id, _)| *id).collect();
        for id in gone {
            self.conns.remove(&id);
            scan.removed.push(id);
        }
        self.failed.retain(|n, _| names.contains(n));
        for name in names {
            if self.conns.values().any(|c| c.name == name) || self.failed.contains_key(&name) {
                continue;
            }
            let id = self.next_id;
            match self.open(id, &name, mappings) {
                Ok(c) => {
                    self.next_id += 1;
                    self.conns.insert(id, c);
                    scan.added.push((id, name));
                }
                Err(e) => {
                    self.failed.insert(name.clone(), e.clone());
                    scan.errors.push((name, e));
                }
            }
        }
        scan
    }

    fn open(&self, id: u64, name: &str, mappings: &[Mapping]) -> Result<Connection, String> {
        let mut mi = midir::MidiInput::new("MixIt").map_err(|e| e.to_string())?;
        mi.ignore(midir::Ignore::All);
        let port = mi
            .ports()
            .into_iter()
            .find(|p| mi.port_name(p).ok().as_deref() == Some(name))
            .ok_or_else(|| format!("{name} went away"))?;
        let tx = self.tx.clone();
        let input = mi
            .connect(
                &port,
                "MixIt in",
                move |_, bytes, _| {
                    let _ = tx.send((id, bytes.to_vec()));
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        // Lights go to the output of the same name, or one the same mapping matches.
        let output = midir::MidiOutput::new("MixIt").ok().and_then(|mo| {
            let ports = mo.ports();
            let mapping = mappings.iter().find(|m| m.matches_port(name));
            let pick = ports
                .iter()
                .find(|p| mo.port_name(p).ok().as_deref() == Some(name))
                .or_else(|| {
                    ports.iter().find(|p| mo.port_name(p).is_ok_and(|n| mapping.is_some_and(|m| m.matches_port(&n))))
                })
                .cloned()?;
            mo.connect(&pick, "MixIt out").ok()
        });
        Ok(Connection { name: name.to_string(), _input: input, output })
    }

    /// Everything that came in since the last call, oldest first.
    pub fn received(&self) -> impl Iterator<Item = (u64, Vec<u8>)> + '_ {
        self.rx.try_iter()
    }

    pub fn send(&mut self, id: u64, bytes: &[u8]) {
        if let Some(out) = self.conns.get_mut(&id).and_then(|c| c.output.as_mut()) {
            let _ = out.send(bytes);
        }
    }

    pub fn close_all(&mut self) -> Vec<u64> {
        let ids = self.conns.keys().copied().collect();
        self.conns.clear();
        self.failed.clear();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mixit_core::actions::registry;
    use mixit_core::midi::built_in;

    fn hub() -> Hub {
        Hub::new(registry(4, 8), 4, built_in(), HashMap::new())
    }

    #[test]
    fn a_known_controller_plays_and_keeps_awake() {
        let mut h = hub();
        h.attach(7, "DDJ-FLX4 MIDI 1", 0.0);
        let d = &h.devices()[0];
        assert!(d.known && d.name == "Pioneer DDJ-FLX4" && d.controls > 100, "{d:?}");
        assert_eq!(
            h.input(7, &[0x90, 0x0B, 0x7F], 0.0, &[false; 4]),
            vec![HubOut::Action { id: "deck.A.play".into(), input: Input::Press }]
        );
        // The keep-alive goes out at once and then every 200 ms.
        let sends = |o: Vec<HubOut>| o.iter().filter(|x| matches!(x, HubOut::Send { .. })).count();
        assert_eq!(sends(h.tick(0.001)), 1);
        assert_eq!(sends(h.tick(0.1)), 0);
        assert_eq!(sends(h.tick(0.21)), 1);
        // Another device's bytes do not reach it.
        assert!(h.input(8, &[0x90, 0x0B, 0x7F], 0.3, &[false; 4]).is_empty());
    }

    #[test]
    fn the_jog_wheel_scratches_the_deck() {
        let mut h = hub();
        h.attach(1, "DDJ-FLX4", 0.0);
        let out = h.input(1, &[0x91, 0x36, 0x7F], 0.0, &[true; 4]);
        assert_eq!(out[0], HubOut::Jog { deck: 1, out: PlatterOut::ScratchStart });
        h.input(1, &[0xB1, 0x22, 0x44], 0.002, &[true; 4]);
        let out = h.tick(0.004);
        assert!(
            out.iter().any(|o| matches!(o, HubOut::Jog { deck: 1, out: PlatterOut::ScratchSpeed(v) } if *v > 0.0)),
            "{out:?}"
        );
        // Pulling the cable out mid-scratch lets go of the record.
        let out = h.detach(1);
        assert!(out.contains(&HubOut::Jog { deck: 1, out: PlatterOut::ScratchEnd }));
        assert!(h.devices().is_empty());
    }

    #[test]
    fn learning_binds_the_next_control_moved() {
        let mut h = hub();
        h.attach(3, "Some Controller", 0.0);
        assert!(!h.devices()[0].known);
        assert!(h.learn("deck.Z.play", None).is_err());
        h.learn("mixer.A.fader", None).unwrap();
        assert_eq!(h.learning().as_deref(), Some("mixer.A.fader"));
        for (k, v) in (10..40).enumerate() {
            assert!(h.input(3, &[0xB0, 0x30, v], 0.01 * k as f64, &[false; 4]).is_empty());
        }
        assert!(h.tick(0.35).iter().all(|o| !matches!(o, HubOut::Learned { .. })));
        let out = h.tick(0.9);
        let Some(HubOut::Learned { binding, .. }) = out.last() else { panic!("{out:?}") };
        assert_eq!(binding.src.to_string(), "cc 1 0x30");
        assert!(h.learning().is_none());
        let d = &h.devices()[0];
        assert!(d.known);
        assert_eq!(d.learned, vec![LearnedControl { control: "cc 1 0x30".into(), action: "mixer.A.fader".into() }]);
        // Now it moves the fader.
        assert_eq!(
            h.input(3, &[0xB0, 0x30, 127], 1.0, &[false; 4]),
            vec![HubOut::Action { id: "mixer.A.fader".into(), input: Input::Value(1.0) }]
        );
        // A button learned on a knob resets it.
        h.learn("mixer.A.eq.low", None).unwrap();
        h.input(3, &[0x90, 0x05, 0x7F], 2.0, &[false; 4]);
        h.input(3, &[0x90, 0x05, 0x00], 2.1, &[false; 4]);
        h.tick(2.7);
        assert_eq!(
            h.input(3, &[0x90, 0x05, 0x7F], 3.0, &[false; 4]),
            vec![HubOut::Action { id: "mixer.A.eq.low".into(), input: Input::Value(0.0) }]
        );
        // Forgetting puts it back.
        h.forget("Some Controller", Some("cc 1 0x30")).unwrap();
        assert!(h.input(3, &[0xB0, 0x30, 127], 4.0, &[false; 4]).is_empty());
        h.forget("Some Controller", None).unwrap();
        assert!(!h.devices()[0].known);
        assert!(h.learned().is_empty());
    }

    #[test]
    fn lights_follow_the_decks_and_send_only_changes() {
        let mut h = hub();
        h.attach(1, "DDJ-FLX4", 0.0);
        let mut decks = [DeckTelemetry::default(); 4];
        decks[0].loaded = true;
        decks[0].playing = true;
        decks[1].loaded = true;
        decks[1].cue = 48_000.0;
        decks[1].position = 48_000.0;
        let toggle = |id: &str| id == "mixer.B.cue";
        let ctx = LightContext {
            decks: &decks,
            sample_rate: 48_000,
            hot_cues: &[0b101, 0, 0, 0],
            toggle: &toggle,
            blink: false,
        };
        assert_eq!(light_level("deck.A.playing", &ctx), 1.0);
        assert_eq!(light_level("deck.B.playing", &ctx), 0.0);
        assert_eq!(light_level("deck.B.cue", &ctx), 1.0);
        assert_eq!(light_level("deck.A.cue", &ctx), 0.0);
        assert_eq!(light_level("deck.A.hotcue.3", &ctx), 1.0);
        assert_eq!(light_level("deck.A.hotcue.2", &ctx), 0.0);
        assert_eq!(light_level("mixer.B.cue", &ctx), 1.0);
        assert_eq!(light_level("deck.Q.playing", &ctx), 0.0);
        let level = |s: &str| light_level(s, &ctx);
        let first = h.lights(&level, false);
        assert!(first.contains(&HubOut::Send { device: 1, bytes: vec![0x90, 0x0B, 0x7F] }));
        assert!(first.contains(&HubOut::Send { device: 1, bytes: vec![0x97, 0x02, 0x7F] }));
        assert!(h.lights(&level, false).is_empty());
        assert_eq!(h.lights(&level, true).len(), first.len());
        // A paused deck's Play blinks.
        let blink = LightContext { blink: true, ..ctx };
        let level = |s: &str| light_level(s, &blink);
        assert!(h.lights(&level, false).contains(&HubOut::Send { device: 1, bytes: vec![0x91, 0x0B, 0x7F] }));
    }
}
