//! DJ controllers over MIDI: what a controller sends, how a mapping turns it into
//! registry actions, the jog wheels, the lights, and learning a control by moving it.
//!
//! Wasm-safe: there are no ports here (`mixit-host::midi` opens those), so the same rules
//! can serve Web MIDI later. A mapping is plain data (JSON): each binding names what the
//! hardware sends (`"in": "note 1 0x0B"`) and the action it drives (`"do": "deck.A.play"`).
//! How the message becomes an action input follows from the action's kind in the
//! registry, so a mapping never repeats what the registry already says:
//!
//! * a button (note, or a CC that sends 127 and 0) presses and releases triggers and
//!   momentary controls, and flips toggles on the press;
//! * a fader or knob (CC, 14-bit CC pair, pitch bend) sets a continuous control through
//!   its taper, picks a choice, or switches a toggle at half way;
//! * a button with a `value` sets that value (a pad that picks a loop size);
//! * an endless encoder (`"rel"`) steps between two actions (`"step:up:down"`) or moves a
//!   continuous control by a little per detent;
//! * `jog.A`, `jog.A.touch`, `jog.A.bend` and `jog.A.search` feed deck A's [`Platter`];
//! * `shift` is the software shift for controllers that do not send shifted controls
//!   on their own.
//!
//! Several bindings may share an input; they fire in file order (a pad that sets the
//! loop size, then turns the loop on).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::actions::{ActionKind, ActionSpec};

// ---------------------------------------------------------------------------- messages

/// A MIDI channel message, as far as controllers use them. Channels are 1–16, as
/// manuals print them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msg {
    /// A note on (`vel` > 0) or off (`vel` 0; a note-off message reads the same).
    Note {
        ch: u8,
        note: u8,
        vel: u8,
    },
    Cc {
        ch: u8,
        cc: u8,
        value: u8,
    },
    /// 0 … 16383, centre 8192.
    Pitch {
        ch: u8,
        value: u16,
    },
}

/// Reads one message. Anything controllers do not use for controls (clock, SysEx,
/// aftertouch, program changes) is `None`.
pub fn parse(bytes: &[u8]) -> Option<Msg> {
    let (&status, data) = bytes.split_first()?;
    let ch = (status & 0x0F) + 1;
    let d = |i: usize| data.get(i).copied().filter(|b| *b < 0x80);
    match status & 0xF0 {
        0x80 => Some(Msg::Note { ch, note: d(0)?, vel: 0 }),
        0x90 => Some(Msg::Note { ch, note: d(0)?, vel: d(1)? }),
        0xB0 => Some(Msg::Cc { ch, cc: d(0)?, value: d(1)? }),
        0xE0 => Some(Msg::Pitch { ch, value: (d(0)? as u16) | ((d(1)? as u16) << 7) }),
        _ => None,
    }
}

/// The kind of message a control sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Note,
    Cc,
    Pitch,
}

/// Which control a message comes from: its kind, channel (1–16) and number. Written in a
/// mapping as `"note 1 0x0B"`, `"cc 7 31"` or `"pitch 3"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Src {
    pub kind: Kind,
    pub ch: u8,
    pub num: u8,
}

impl Src {
    pub const fn note(ch: u8, num: u8) -> Src {
        Src { kind: Kind::Note, ch, num }
    }
    pub const fn cc(ch: u8, num: u8) -> Src {
        Src { kind: Kind::Cc, ch, num }
    }

    /// The message that sets this control's light to `value` (0 … 127).
    pub fn message(&self, value: u8) -> [u8; 3] {
        let ch = self.ch.clamp(1, 16) - 1;
        let v = value.min(127);
        match self.kind {
            Kind::Note => [0x90 | ch, self.num & 0x7F, v],
            Kind::Cc => [0xB0 | ch, self.num & 0x7F, v],
            Kind::Pitch => [0xE0 | ch, 0, v],
        }
    }
}

impl Msg {
    pub fn src(&self) -> Src {
        match *self {
            Msg::Note { ch, note, .. } => Src::note(ch, note),
            Msg::Cc { ch, cc, .. } => Src::cc(ch, cc),
            Msg::Pitch { ch, .. } => Src { kind: Kind::Pitch, ch, num: 0 },
        }
    }

    /// The raw 7-bit value (velocity, CC value, or the top 7 bits of a pitch bend).
    pub fn value7(&self) -> u8 {
        match *self {
            Msg::Note { vel, .. } => vel,
            Msg::Cc { value, .. } => value,
            Msg::Pitch { value, .. } => (value >> 7) as u8,
        }
    }
}

impl std::fmt::Display for Src {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind {
            Kind::Note => write!(f, "note {} 0x{:02X}", self.ch, self.num),
            Kind::Cc => write!(f, "cc {} 0x{:02X}", self.ch, self.num),
            Kind::Pitch => write!(f, "pitch {}", self.ch),
        }
    }
}

impl From<Src> for String {
    fn from(s: Src) -> String {
        s.to_string()
    }
}

impl TryFrom<String> for Src {
    type Error = String;
    fn try_from(s: String) -> Result<Src, String> {
        s.parse()
    }
}

fn number(s: &str) -> Option<u32> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

impl std::str::FromStr for Src {
    type Err = String;
    fn from_str(s: &str) -> Result<Src, String> {
        let bad = || format!("\"{s}\" is not a MIDI control (try \"note 1 0x0B\", \"cc 7 31\" or \"pitch 1\")");
        let parts: Vec<&str> = s.split_whitespace().collect();
        let kind = match parts.first().map(|p| p.to_ascii_lowercase()) {
            Some(k) if k == "note" => Kind::Note,
            Some(k) if k == "cc" => Kind::Cc,
            Some(k) if k == "pitch" => Kind::Pitch,
            _ => return Err(bad()),
        };
        let ch = parts.get(1).and_then(|c| number(c)).filter(|c| (1..=16).contains(c)).ok_or_else(bad)? as u8;
        let num = match kind {
            Kind::Pitch if parts.len() == 2 => 0,
            Kind::Pitch => return Err(bad()),
            _ if parts.len() == 3 => number(parts[2]).filter(|n| *n < 128).ok_or_else(bad)? as u8,
            _ => return Err(bad()),
        };
        Ok(Src { kind, ch, num })
    }
}

/// How an endless encoder or a jog wheel says which way it turned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rel {
    /// 64 is still, 65 is one step forward, 63 one step back (Pioneer, Numark).
    #[default]
    Offset,
    /// 1 is one step forward, 127 one step back (Native Instruments, many others).
    Twos,
}

impl Rel {
    /// Steps turned (positive = clockwise).
    pub fn delta(self, v: u8) -> i32 {
        match self {
            Rel::Offset => v as i32 - 64,
            Rel::Twos if v < 64 => v as i32,
            Rel::Twos => v as i32 - 128,
        }
    }
}

// ---------------------------------------------------------------------------- mappings

/// What a binding drives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A registry action.
    Action(String),
    /// Turning an endless encoder presses `up` per clockwise detent and `down` the other way.
    Step { up: String, down: String },
    /// A deck's jog wheel (0 = deck A).
    Jog { deck: usize, part: JogPart },
    /// The software shift.
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JogPart {
    /// The top of the platter: scratches while touched, bends the tempo otherwise.
    Turn,
    /// Touching the top.
    Touch,
    /// The outer rim: always bends the tempo.
    Bend,
    /// Fast search (usually Shift and the platter).
    Search,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Action(id) => write!(f, "{id}"),
            Target::Step { up, down } => write!(f, "step:{up}:{down}"),
            Target::Shift => write!(f, "shift"),
            Target::Jog { deck, part } => {
                let l = (b'A' + *deck as u8) as char;
                match part {
                    JogPart::Turn => write!(f, "jog.{l}"),
                    JogPart::Touch => write!(f, "jog.{l}.touch"),
                    JogPart::Bend => write!(f, "jog.{l}.bend"),
                    JogPart::Search => write!(f, "jog.{l}.search"),
                }
            }
        }
    }
}

impl std::str::FromStr for Target {
    type Err = String;
    fn from_str(s: &str) -> Result<Target, String> {
        if s == "shift" {
            return Ok(Target::Shift);
        }
        if let Some(rest) = s.strip_prefix("step:") {
            let (up, down) = rest.split_once(':').ok_or_else(|| format!("\"{s}\": write step:<up>:<down>"))?;
            return Ok(Target::Step { up: up.into(), down: down.into() });
        }
        if let Some(rest) = s.strip_prefix("jog.") {
            let mut p = rest.split('.');
            let l = p.next().unwrap_or_default();
            let deck = match l.as_bytes() {
                [c @ b'A'..=b'D'] => (c - b'A') as usize,
                _ => return Err(format!("\"{s}\": the jog wheel needs a deck letter A–D")),
            };
            let part = match p.next() {
                None => JogPart::Turn,
                Some("touch") => JogPart::Touch,
                Some("bend") => JogPart::Bend,
                Some("search") => JogPart::Search,
                Some(o) => return Err(format!("\"{s}\": no jog part \"{o}\"")),
            };
            return Ok(Target::Jog { deck, part });
        }
        if s.is_empty() {
            return Err("an empty action".into());
        }
        Ok(Target::Action(s.into()))
    }
}

impl From<Target> for String {
    fn from(t: Target) -> String {
        t.to_string()
    }
}

impl TryFrom<String> for Target {
    type Error = String;
    fn try_from(s: String) -> Result<Target, String> {
        s.parse()
    }
}

impl Serialize for Target {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Target {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Target, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One control on the controller and what it does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    #[serde(rename = "in")]
    pub src: Src,
    #[serde(rename = "do")]
    pub target: Target,
    /// For a 14-bit fader or knob: where its fine half arrives (usually the CC 32 above).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lsb: Option<Src>,
    /// An endless encoder, and how it counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<Rel>,
    /// Only while the software shift is held (`true`) or not held (`false`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<bool>,
    /// Turns a fader's direction around.
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert: bool,
    /// A button that sets this value (a continuous value, or a choice's index).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

impl Binding {
    pub fn new(src: Src, target: Target) -> Binding {
        Binding { src, target, lsb: None, rel: None, shift: None, invert: false, value: None }
    }
}

/// A light (or a meter) on the controller and the state it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    #[serde(rename = "out")]
    pub dst: Src,
    /// What it shows: `deck.A.playing`, `deck.A.cue`, `deck.A.sync`, `deck.A.hotcue.3`,
    /// `deck.A.loop`, `mixer.A.cue`, `deck.A.meter` (a level, 0 … `on`) and the others in
    /// [`LIGHT_STATES`].
    pub state: String,
    #[serde(default = "full")]
    pub on: u8,
    #[serde(default)]
    pub off: u8,
}

fn full() -> u8 {
    0x7F
}

/// The states a light can show, per deck letter where the name has `X`.
pub const LIGHT_STATES: &[&str] = &[
    "deck.X.playing",
    "deck.X.cue",
    "deck.X.sync",
    "deck.X.master",
    "deck.X.keylock",
    "deck.X.slip",
    "deck.X.reverse",
    "deck.X.loop",
    "deck.X.loaded",
    "deck.X.beat",
    "deck.X.meter",
    "deck.X.hotcue.N",
    "mixer.X.cue",
];

impl Light {
    /// The message for a state level (0 … 1; on/off states are 0 or 1).
    pub fn message(&self, level: f32) -> [u8; 3] {
        let v = if self.state.ends_with(".meter") {
            (level.clamp(0.0, 1.0) * self.on as f32).round() as u8
        } else if level >= 0.5 {
            self.on
        } else {
            self.off
        };
        self.dst.message(v)
    }
}

/// A message sent again and again while the controller is connected (some controllers
/// drop into a demo light show without one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeepAlive {
    pub every_ms: u32,
    pub bytes: Vec<u8>,
}

/// Everything MixIt knows about one controller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    pub name: String,
    /// Parts of the port names it shows up as (any one matches, ignoring case).
    #[serde(default)]
    pub ports: Vec<String>,
    /// Steps per turn of the jog wheel's top.
    #[serde(default = "ticks_per_turn")]
    pub jog_ticks: f64,
    /// Sent once when it connects (each a whole message, SysEx included).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hello: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keepalive: Option<KeepAlive>,
    pub controls: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<Light>,
}

fn ticks_per_turn() -> f64 {
    720.0
}

impl Mapping {
    /// An empty mapping, for a controller MixIt does not know yet (learned controls go
    /// on top of it).
    pub fn empty(name: &str) -> Mapping {
        Mapping {
            name: name.into(),
            ports: vec![],
            jog_ticks: ticks_per_turn(),
            hello: vec![],
            keepalive: None,
            controls: vec![],
            lights: vec![],
        }
    }

    pub fn matches_port(&self, port: &str) -> bool {
        let p = port.to_lowercase();
        self.ports.iter().any(|m| !m.is_empty() && p.contains(&m.to_lowercase()))
    }

    /// This mapping with `learned` controls on top: a learned control replaces whatever
    /// the mapping had on the same input, and is the only one on its action.
    pub fn with_learned(&self, learned: &[Binding]) -> Mapping {
        let mut m = self.clone();
        for b in learned {
            m.controls.retain(|c| c.src != b.src && !(c.target == b.target && c.shift == b.shift));
        }
        m.controls.extend(learned.iter().cloned());
        m
    }

    /// Problems a mapping file has: actions the registry does not know, light states
    /// MixIt does not show, jog wheels without a deck to turn. Empty when it is fine.
    pub fn check(&self, registry: &[ActionSpec]) -> Vec<String> {
        let known = |id: &str| registry.iter().any(|a| a.id == id);
        let mut out = vec![];
        for b in &self.controls {
            match &b.target {
                Target::Action(id) if !known(id) => out.push(format!("{}: no action {id}", b.src)),
                Target::Step { up, down } => {
                    for id in [up, down] {
                        if !known(id) {
                            out.push(format!("{}: no action {id}", b.src));
                        }
                    }
                }
                Target::Jog { deck, .. } if !known(&format!("deck.{}.play", (b'A' + *deck as u8) as char)) => {
                    out.push(format!("{}: no deck for {}", b.src, b.target))
                }
                _ => {}
            }
            if let Some(lsb) = b.lsb
                && lsb.kind != Kind::Cc
            {
                out.push(format!("{}: the fine half must be a CC, not {lsb}", b.src));
            }
        }
        for l in &self.lights {
            if light_pattern(&l.state).is_none() {
                out.push(format!("{}: MixIt shows no state called {}", l.dst, l.state));
            }
        }
        out
    }
}

/// `deck.B.hotcue.3` → `deck.X.hotcue.N`, if it is one of [`LIGHT_STATES`].
pub fn light_pattern(state: &str) -> Option<&'static str> {
    let p: Vec<&str> = state.split('.').collect();
    let letter = |s: &str| matches!(s.as_bytes(), [b'A'..=b'D']);
    let shape = match p.as_slice() {
        ["deck", d, "hotcue", n] if letter(d) && matches!(n.parse::<u8>(), Ok(1..=8)) => "deck.X.hotcue.N".to_string(),
        [a, d, rest @ ..] if letter(d) => format!("{a}.X.{}", rest.join(".")),
        _ => return None,
    };
    LIGHT_STATES.iter().copied().find(|s| *s == shape)
}

// ---------------------------------------------------------------------------- translating

/// An action input, as the engine's dispatcher takes it (`mixit-engine::actions::ActionInput`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Press,
    Release,
    Value(f64),
    Set(bool),
    Choice(usize),
}

/// What a message asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Action { id: String, input: Input },
    Jog { deck: usize, event: JogEvent },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JogEvent {
    Touch(bool),
    /// Steps turned on the top (positive = forward).
    Turn(i32),
    /// Steps turned on the rim.
    Bend(i32),
    Search(i32),
}

/// Turns one controller's messages into actions, following its mapping.
pub struct Translator {
    mapping: Mapping,
    kinds: HashMap<String, ActionKind>,
    by_src: HashMap<Src, Vec<usize>>,
    /// Fine halves of 14-bit controls → the bindings they finish.
    by_lsb: HashMap<Src, Vec<usize>>,
    /// Last coarse half per 14-bit control.
    msb: HashMap<Src, u8>,
    /// Button state per input, so a CC button presses once per push.
    down: HashMap<Src, bool>,
    /// The bindings each held button pressed.
    held: HashMap<Src, Vec<usize>>,
    /// Values encoders and buttons moved continuous controls to.
    values: HashMap<String, f64>,
    shift: bool,
}

impl Translator {
    pub fn new(mapping: Mapping, registry: &[ActionSpec]) -> Translator {
        let kinds = registry.iter().map(|a| (a.id.clone(), a.kind.clone())).collect();
        let mut by_src: HashMap<Src, Vec<usize>> = HashMap::new();
        let mut by_lsb: HashMap<Src, Vec<usize>> = HashMap::new();
        for (i, b) in mapping.controls.iter().enumerate() {
            by_src.entry(b.src).or_default().push(i);
            if let Some(l) = b.lsb {
                by_lsb.entry(l).or_default().push(i);
            }
        }
        Translator {
            mapping,
            kinds,
            by_src,
            by_lsb,
            msb: HashMap::new(),
            down: HashMap::new(),
            held: HashMap::new(),
            values: HashMap::new(),
            shift: false,
        }
    }

    pub fn mapping(&self) -> &Mapping {
        &self.mapping
    }

    /// Tells the translator where a continuous control is now (moved on screen, say), so
    /// an encoder carries on from there.
    pub fn observe(&mut self, id: &str, value: f64) {
        if self.values.contains_key(id) {
            self.values.insert(id.to_string(), value);
        }
    }

    pub fn input(&mut self, msg: Msg) -> Vec<Out> {
        let src = msg.src();
        let mut out = vec![];
        if let Some(fine) = self.by_lsb.get(&src).cloned() {
            for i in fine {
                let b = self.mapping.controls[i].clone();
                if !self.shift_ok(&b) {
                    continue;
                }
                let coarse = self.msb.get(&b.src).copied().unwrap_or(0) as u32;
                let norm = ((coarse << 7) | msg.value7() as u32) as f64 / 16383.0;
                self.fader(&b, norm, &mut out);
            }
        }
        let Some(list) = self.by_src.get(&src).cloned() else { return out };
        // A button's state follows the message itself, not each binding.
        let pressed = match msg {
            Msg::Note { vel, .. } => vel > 0,
            Msg::Cc { value, .. } => value >= 64,
            Msg::Pitch { value, .. } => value >= 8192,
        };
        let was = self.down.insert(src, pressed).unwrap_or(false);
        // A release goes to what the press reached, even if Shift changed in between.
        let list: Vec<usize> = match self.held.remove(&src) {
            Some(held) if !pressed && was => held,
            _ => list.into_iter().filter(|&i| self.shift_ok(&self.mapping.controls[i])).collect(),
        };
        if pressed && !was {
            self.held.insert(src, list.clone());
        }
        for i in list {
            let b = self.mapping.controls[i].clone();
            if b.lsb.is_some() {
                // The coarse half waits for its fine half.
                self.msb.insert(b.src, msg.value7());
                continue;
            }
            match &b.target {
                Target::Shift => self.shift = pressed,
                Target::Jog { deck, part } => {
                    let deck = *deck;
                    let rel = b.rel.unwrap_or_default();
                    let event = match part {
                        JogPart::Touch => JogEvent::Touch(pressed),
                        JogPart::Turn => JogEvent::Turn(rel.delta(msg.value7())),
                        JogPart::Bend => JogEvent::Bend(rel.delta(msg.value7())),
                        JogPart::Search => JogEvent::Search(rel.delta(msg.value7())),
                    };
                    out.push(Out::Jog { deck, event });
                }
                Target::Step { up, down } => {
                    let d = b.rel.unwrap_or(Rel::Twos).delta(msg.value7());
                    let id = if d > 0 { up } else { down };
                    for _ in 0..d.unsigned_abs().min(16) {
                        out.push(Out::Action { id: id.clone(), input: Input::Press });
                        out.push(Out::Action { id: id.clone(), input: Input::Release });
                    }
                }
                Target::Action(id) => {
                    let kind = self.kinds.get(id).cloned();
                    if let Some(rel) = b.rel {
                        self.encoder(id, kind.as_ref(), rel.delta(msg.value7()), &mut out);
                    } else if matches!(msg, Msg::Note { .. }) || b.value.is_some() || !is_level(kind.as_ref()) {
                        if pressed != was || matches!(msg, Msg::Note { .. }) {
                            self.button(&b, id, kind.as_ref(), pressed, &mut out);
                        }
                    } else {
                        let norm = match msg {
                            Msg::Pitch { value, .. } => value as f64 / 16383.0,
                            _ => msg.value7() as f64 / 127.0,
                        };
                        self.fader(&b, norm, &mut out);
                    }
                }
            }
        }
        out
    }

    fn shift_ok(&self, b: &Binding) -> bool {
        b.shift.is_none_or(|s| s == self.shift)
    }

    fn button(&mut self, b: &Binding, id: &str, kind: Option<&ActionKind>, pressed: bool, out: &mut Vec<Out>) {
        let act = |input| Out::Action { id: id.to_string(), input };
        match (kind, b.value) {
            (Some(ActionKind::Continuous { spec }), Some(v)) => {
                if pressed {
                    let v = (v as f32).clamp(spec.min, spec.max) as f64;
                    self.values.insert(id.to_string(), v);
                    out.push(act(Input::Value(v)));
                }
            }
            (Some(ActionKind::Choice { options, .. }), Some(v)) => {
                if pressed {
                    out.push(act(Input::Choice((v.max(0.0) as usize).min(options.len().saturating_sub(1)))));
                }
            }
            (Some(ActionKind::Toggle), Some(v)) => {
                if pressed {
                    out.push(act(Input::Set(v >= 0.5)));
                }
            }
            (Some(ActionKind::Toggle), None) => {
                if pressed {
                    out.push(act(Input::Press));
                }
            }
            // Triggers, momentary controls, and actions the app handles (unknown here).
            _ => out.push(act(if pressed { Input::Press } else { Input::Release })),
        }
    }

    fn fader(&mut self, b: &Binding, norm: f64, out: &mut Vec<Out>) {
        let Target::Action(id) = &b.target else { return };
        let norm = if b.invert { 1.0 - norm } else { norm }.clamp(0.0, 1.0);
        let act = |input| Out::Action { id: id.clone(), input };
        match self.kinds.get(id) {
            Some(ActionKind::Continuous { spec }) => {
                // A centred control rests exactly on its default at the middle of the
                // travel (64 of 127, or 8192 of 16383).
                let mid = (norm - 0.5).abs() < 0.5 / 127.0;
                let v = if mid && spec.taper == crate::params::Taper::Centered {
                    spec.default as f64
                } else {
                    spec.from_normalized(norm as f32) as f64
                };
                out.push(act(Input::Value(v)));
            }
            Some(ActionKind::Choice { options, .. }) => {
                let n = options.len().max(1);
                out.push(act(Input::Choice(((norm * n as f64) as usize).min(n - 1))));
            }
            Some(ActionKind::Toggle) => out.push(act(Input::Set(norm >= 0.5))),
            _ => {
                let pressed = norm >= 0.5;
                let was = self.down.insert(b.src, pressed).unwrap_or(false);
                if pressed != was {
                    out.push(act(if pressed { Input::Press } else { Input::Release }));
                }
            }
        }
    }

    fn encoder(&mut self, id: &str, kind: Option<&ActionKind>, delta: i32, out: &mut Vec<Out>) {
        if delta == 0 {
            return;
        }
        match kind {
            Some(ActionKind::Continuous { spec }) => {
                // 64 detents from one end to the other.
                let cur = self.values.get(id).copied().unwrap_or(spec.default as f64);
                let n = spec.to_normalized(cur as f32) as f64 + delta as f64 / 64.0;
                let v = spec.from_normalized(n.clamp(0.0, 1.0) as f32) as f64;
                self.values.insert(id.to_string(), v);
                out.push(Out::Action { id: id.to_string(), input: Input::Value(v) });
            }
            Some(ActionKind::Choice { options, default }) => {
                let cur = self.values.get(id).copied().unwrap_or(*default as f64) as i64;
                let next = (cur + delta.signum() as i64).clamp(0, options.len() as i64 - 1);
                self.values.insert(id.to_string(), next as f64);
                out.push(Out::Action { id: id.to_string(), input: Input::Choice(next as usize) });
            }
            _ => {
                for _ in 0..delta.unsigned_abs().min(16) {
                    out.push(Out::Action { id: id.to_string(), input: Input::Press });
                    out.push(Out::Action { id: id.to_string(), input: Input::Release });
                }
            }
        }
    }
}

fn is_level(kind: Option<&ActionKind>) -> bool {
    matches!(kind, Some(ActionKind::Continuous { .. } | ActionKind::Choice { .. }))
}

// ---------------------------------------------------------------------------- jog wheels

/// Platter turns per second at normal speed (a 33⅓ rpm record).
pub const PLATTER_TURNS_PER_SECOND: f64 = 33.0 / 60.0 + 1.0 / 180.0;
/// How fast Search moves through the track, against scratching.
pub const SEARCH_SPEED: f64 = 12.0;
/// How long the platter can sit still before a scratch started by turning it (not by
/// touching it) ends, in seconds.
const AUTO_SCRATCH_IDLE: f64 = 0.08;
/// How long the platter can sit still under the hand before the record is held dead
/// still (the filter below would otherwise creep to a stop), in seconds.
const STILL: f64 = 0.06;
/// How long after the rim stops the tempo bend lets go, in seconds.
const BEND_IDLE: f64 = 0.06;
/// The scratch speed follows the hand through an alpha-beta filter, a tick every 4 ms
/// or so: it holds a steady hand within half a percent and catches a change of
/// direction in about 80 ms, where a plain average of the steps either jitters or lags.
const SCRATCH_ALPHA: f64 = 0.3;
const SCRATCH_BETA: f64 = 0.03;

/// What the engine should do with the deck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlatterOut {
    ScratchStart,
    /// Playback speed while scratching (1.0 = normal forward).
    ScratchSpeed(f64),
    ScratchEnd,
    /// Momentary tempo bend, −1 … 1 of the bend range.
    Nudge(f64),
}

/// A deck's jog wheel. Touching the top holds the record; turning it then scratches.
/// Turning the rim (or the top without touching it) while the deck plays bends the tempo
/// to line the beats up; turning it while the deck is stopped moves through the track.
/// Call [`Platter::tick`] every 4 ms or so: it turns the steps that came in since the
/// last tick into a smooth speed.
#[derive(Clone, Debug)]
pub struct Platter {
    ticks_per_turn: f64,
    touched: bool,
    scratching: bool,
    /// Started by turning, not touching: ends on its own once the platter stops.
    auto: bool,
    /// Steps since the last tick.
    pending: f64,
    /// Where the hand has put the platter (turns since the scratch began)…
    measured: f64,
    /// …and the filter's estimate of its position and speed (turns per second).
    pos: f64,
    vel: f64,
    sent_speed: f64,
    last_tick: Option<f64>,
    last_turn: f64,
    bend_pending: f64,
    bend: f64,
    /// When the last rim step came in, and when a tick last turned rim steps into a bend.
    last_bend: f64,
    bend_tick: f64,
}

impl Platter {
    pub fn new(ticks_per_turn: f64) -> Platter {
        Platter {
            ticks_per_turn: ticks_per_turn.max(1.0),
            touched: false,
            scratching: false,
            auto: false,
            pending: 0.0,
            measured: 0.0,
            pos: 0.0,
            vel: 0.0,
            sent_speed: f64::NAN,
            last_tick: None,
            last_turn: f64::NEG_INFINITY,
            bend_pending: 0.0,
            bend: 0.0,
            last_bend: f64::NEG_INFINITY,
            bend_tick: f64::NEG_INFINITY,
        }
    }

    pub fn scratching(&self) -> bool {
        self.scratching
    }

    /// A jog event at time `now` (seconds). `playing` is whether the deck plays.
    pub fn event(&mut self, event: JogEvent, now: f64, playing: bool) -> Vec<PlatterOut> {
        let mut out = vec![];
        match event {
            JogEvent::Touch(on) => {
                self.touched = on;
                if on {
                    if !self.scratching {
                        out.push(PlatterOut::ScratchStart);
                    }
                    // A hand on the record stops it.
                    self.start(now);
                    self.auto = false;
                    out.push(self.send_speed());
                } else if self.scratching {
                    if playing {
                        self.end(&mut out);
                    } else {
                        // Let go of a stopped deck: it stays where it was put.
                        self.auto = true;
                        self.last_turn = now;
                    }
                }
            }
            JogEvent::Turn(d) if self.touched || !playing => self.turn(d as f64, now, &mut out),
            JogEvent::Turn(d) | JogEvent::Bend(d) => {
                if self.scratching {
                    self.turn(d as f64, now, &mut out);
                } else {
                    self.bend_pending += d as f64;
                    self.last_bend = now;
                }
            }
            JogEvent::Search(d) => self.turn(d as f64 * SEARCH_SPEED, now, &mut out),
        }
        out
    }

    fn start(&mut self, now: f64) {
        self.scratching = true;
        self.pending = 0.0;
        self.measured = 0.0;
        self.pos = 0.0;
        self.vel = 0.0;
        self.last_tick = Some(now);
        self.last_turn = now;
    }

    fn turn(&mut self, d: f64, now: f64, out: &mut Vec<PlatterOut>) {
        if !self.scratching {
            out.push(PlatterOut::ScratchStart);
            self.start(now);
            self.auto = !self.touched;
        }
        self.pending += d;
        self.last_turn = now;
    }

    fn end(&mut self, out: &mut Vec<PlatterOut>) {
        self.scratching = false;
        self.auto = false;
        self.pending = 0.0;
        self.vel = 0.0;
        self.sent_speed = f64::NAN;
        self.last_tick = None;
        out.push(PlatterOut::ScratchEnd);
    }

    fn send_speed(&mut self) -> PlatterOut {
        let speed = self.vel / PLATTER_TURNS_PER_SECOND;
        self.sent_speed = speed;
        PlatterOut::ScratchSpeed(speed)
    }

    /// Call every 4 ms or so.
    pub fn tick(&mut self, now: f64) -> Vec<PlatterOut> {
        let mut out = vec![];
        if self.scratching {
            let dt = (now - self.last_tick.unwrap_or(now)).max(0.0);
            if dt > 0.0 {
                self.measured += self.pending / self.ticks_per_turn;
                self.pending = 0.0;
                let predicted = self.pos + self.vel * dt;
                let r = self.measured - predicted;
                self.pos = predicted + SCRATCH_ALPHA * r;
                self.vel += SCRATCH_BETA / dt * r;
                if now - self.last_turn > STILL {
                    self.pos = self.measured;
                    self.vel = 0.0;
                }
                self.last_tick = Some(now);
                let speed = self.vel / PLATTER_TURNS_PER_SECOND;
                if (speed - self.sent_speed).abs() > 1e-4 || self.sent_speed.is_nan() {
                    out.push(self.send_speed());
                }
            }
            if self.auto && now - self.last_turn > AUTO_SCRATCH_IDLE {
                self.end(&mut out);
            }
        }
        if self.bend_pending != 0.0 {
            // Steps per second since the last tick that had any, as a share of a quick
            // spin (about a turn a second).
            let dt = (now - self.bend_tick).clamp(0.004, 0.05);
            self.bend = (self.bend_pending / self.ticks_per_turn / dt).clamp(-1.0, 1.0);
            self.bend_pending = 0.0;
            self.bend_tick = now;
            out.push(PlatterOut::Nudge(self.bend));
        } else if self.bend != 0.0 && now - self.last_bend > BEND_IDLE {
            self.bend = 0.0;
            out.push(PlatterOut::Nudge(0.0));
        }
        out
    }
}

// ---------------------------------------------------------------------------- learning

/// What a control turned out to be while it was being learned.
#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    pub src: Src,
    pub lsb: Option<Src>,
    pub rel: Option<Rel>,
    /// It sent only presses and releases.
    pub button: bool,
}

/// Watches the messages that come in while a control is being learned and works out what
/// the control is: a button, a fader or knob (with a 14-bit fine half when one arrives
/// alongside it, on the CC 32 above), or an endless encoder.
#[derive(Default)]
pub struct Learner {
    first: Option<Src>,
    values: Vec<u8>,
    lsb: Option<Src>,
}

impl Learner {
    pub fn feed(&mut self, msg: Msg) {
        let src = msg.src();
        match self.first {
            None => {
                self.first = Some(src);
                self.values.push(msg.value7());
            }
            Some(f) if f == src => self.values.push(msg.value7()),
            Some(f) if f.kind == Kind::Cc && src.kind == Kind::Cc && f.ch == src.ch && src.num == f.num + 32 => {
                self.lsb = Some(src)
            }
            // A 14-bit control whose fine half arrived first.
            Some(f) if f.kind == Kind::Cc && src.kind == Kind::Cc && f.ch == src.ch && f.num == src.num + 32 => {
                self.first = Some(src);
                self.lsb = Some(f);
                self.values = vec![msg.value7()];
            }
            _ => {}
        }
    }

    pub fn has_input(&self) -> bool {
        self.first.is_some()
    }

    /// What was learned, once anything came in.
    pub fn finish(&self) -> Option<Learned> {
        let src = self.first?;
        if src.kind == Kind::Note {
            return Some(Learned { src, lsb: None, rel: None, button: true });
        }
        if src.kind == Kind::Pitch {
            return Some(Learned { src, lsb: None, rel: None, button: false });
        }
        let v = &self.values;
        let button = v.iter().all(|&x| x == 0 || x == 127);
        // Endless encoders send small steps either side of a centre, never a sweep.
        let offset = v.len() >= 2 && v.iter().all(|&x| (56..=72).contains(&x) && x != 64);
        let twos = v.len() >= 2 && v.iter().all(|&x| (1..=8).contains(&x) || (120..=127).contains(&x)) && !button;
        let rel = if self.lsb.is_some() {
            None
        } else if offset {
            Some(Rel::Offset)
        } else if twos {
            Some(Rel::Twos)
        } else {
            None
        };
        Some(Learned { src, lsb: self.lsb, rel, button: button && self.lsb.is_none() && v.len() <= 2 })
    }
}

/// The mappings MixIt ships, as `(file name, JSON)`.
pub const BUILT_IN: &[(&str, &str)] = &[("pioneer-ddj-flx4.json", include_str!("../mappings/pioneer-ddj-flx4.json"))];

impl Mapping {
    pub fn from_json(json: &str) -> Result<Mapping, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

/// The mappings MixIt ships, read.
pub fn built_in() -> Vec<Mapping> {
    BUILT_IN.iter().filter_map(|(_, json)| Mapping::from_json(json).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::registry;

    fn reg() -> Vec<ActionSpec> {
        registry(4, 8)
    }

    fn b(src: &str, target: &str) -> Binding {
        Binding::new(src.parse().unwrap(), target.parse().unwrap())
    }

    fn tr(controls: Vec<Binding>) -> Translator {
        let mut m = Mapping::empty("test");
        m.controls = controls;
        Translator::new(m, &reg())
    }

    fn act(id: &str, input: Input) -> Out {
        Out::Action { id: id.into(), input }
    }

    #[test]
    fn reads_messages() {
        assert_eq!(parse(&[0x90, 0x0B, 0x7F]), Some(Msg::Note { ch: 1, note: 0x0B, vel: 127 }));
        assert_eq!(parse(&[0x91, 0x0B, 0x00]), Some(Msg::Note { ch: 2, note: 0x0B, vel: 0 }));
        assert_eq!(parse(&[0x82, 0x0B, 0x40]), Some(Msg::Note { ch: 3, note: 0x0B, vel: 0 }));
        assert_eq!(parse(&[0xB6, 0x1F, 0x40]), Some(Msg::Cc { ch: 7, cc: 0x1F, value: 64 }));
        assert_eq!(parse(&[0xE0, 0x00, 0x40]), Some(Msg::Pitch { ch: 1, value: 8192 }));
        assert_eq!(parse(&[0xF8]), None);
        assert_eq!(parse(&[0x90, 0x0B]), None);
        assert_eq!(parse(&[0xF0, 0x00, 0x40, 0xF7]), None);
    }

    #[test]
    fn controls_are_written_the_way_manuals_print_them() {
        let s: Src = "note 1 0x0B".parse().unwrap();
        assert_eq!(s, Src::note(1, 11));
        assert_eq!(s.to_string(), "note 1 0x0B");
        assert_eq!("cc 16 127".parse::<Src>().unwrap(), Src::cc(16, 127));
        assert_eq!("pitch 2".parse::<Src>().unwrap(), Src { kind: Kind::Pitch, ch: 2, num: 0 });
        for bad in ["note 0 1", "note 17 1", "cc 1 128", "cc 1", "knob 1 2", "pitch 1 3", ""] {
            assert!(bad.parse::<Src>().is_err(), "{bad}");
        }
        assert_eq!(s.message(127), [0x90, 0x0B, 0x7F]);
        assert_eq!(Src::cc(2, 2).message(200), [0xB1, 0x02, 0x7F]);
    }

    #[test]
    fn buttons_press_and_release_by_kind() {
        let mut t =
            tr(vec![b("note 1 0x0B", "deck.A.play"), b("note 1 0x0C", "deck.A.cue"), b("note 1 0x58", "deck.A.sync")]);
        let on = |n| Msg::Note { ch: 1, note: n, vel: 127 };
        let off = |n| Msg::Note { ch: 1, note: n, vel: 0 };
        assert_eq!(t.input(on(0x0B)), vec![act("deck.A.play", Input::Press)]);
        assert_eq!(t.input(off(0x0B)), vec![act("deck.A.play", Input::Release)]);
        assert_eq!(t.input(on(0x0C)), vec![act("deck.A.cue", Input::Press)]);
        assert_eq!(t.input(off(0x0C)), vec![act("deck.A.cue", Input::Release)]);
        // A toggle flips on the press only.
        assert_eq!(t.input(on(0x58)), vec![act("deck.A.sync", Input::Press)]);
        assert_eq!(t.input(off(0x58)), vec![]);
        // Nothing for a control the mapping does not name.
        assert_eq!(t.input(on(0x10)), vec![]);
    }

    #[test]
    fn cc_buttons_press_once_per_push() {
        let mut t = tr(vec![b("cc 1 0x10", "deck.A.play")]);
        let cc = |v| Msg::Cc { ch: 1, cc: 0x10, value: v };
        assert_eq!(t.input(cc(127)), vec![act("deck.A.play", Input::Press)]);
        assert_eq!(t.input(cc(127)), vec![]);
        assert_eq!(t.input(cc(0)), vec![act("deck.A.play", Input::Release)]);
    }

    #[test]
    fn faders_follow_the_controls_taper_and_rest_on_the_middle() {
        let mut t = tr(vec![
            b("cc 1 0x13", "mixer.A.fader"),
            b("cc 1 0x07", "mixer.A.eq.high"),
            b("cc 7 0x1F", "mixer.crossfader"),
        ]);
        let cc = |n, v| Msg::Cc { ch: if n == 0x1F { 7 } else { 1 }, cc: n, value: v };
        assert_eq!(t.input(cc(0x13, 127)), vec![act("mixer.A.fader", Input::Value(1.0))]);
        assert_eq!(t.input(cc(0x13, 0)), vec![act("mixer.A.fader", Input::Value(0.0))]);
        // EQ: middle is exactly 0 dB, the ends are the kill and the boost.
        assert_eq!(t.input(cc(0x07, 64)), vec![act("mixer.A.eq.high", Input::Value(0.0))]);
        let Out::Action { input: Input::Value(lo), .. } = t.input(cc(0x07, 0))[0] else { panic!() };
        assert_eq!(lo, -26.0);
        let Out::Action { input: Input::Value(hi), .. } = t.input(cc(0x07, 127))[0] else { panic!() };
        assert!((hi - 6.0).abs() < 1e-6);
        assert_eq!(t.input(cc(0x1F, 64)), vec![act("mixer.crossfader", Input::Value(0.0))]);
    }

    #[test]
    fn fourteen_bit_faders_wait_for_their_fine_half() {
        let mut f = b("cc 1 0x13", "mixer.A.fader");
        f.lsb = Some(Src::cc(1, 0x33));
        let mut t = tr(vec![f]);
        assert_eq!(t.input(Msg::Cc { ch: 1, cc: 0x13, value: 0x40 }), vec![]);
        let out = t.input(Msg::Cc { ch: 1, cc: 0x33, value: 0x00 });
        let Out::Action { input: Input::Value(v), .. } = out[0] else { panic!() };
        assert!((v - 8192.0 / 16383.0).abs() < 1e-6, "{v}");
        assert_eq!(t.input(Msg::Cc { ch: 1, cc: 0x13, value: 0x7F }), vec![]);
        assert_eq!(t.input(Msg::Cc { ch: 1, cc: 0x33, value: 0x7F }), vec![act("mixer.A.fader", Input::Value(1.0))]);
    }

    #[test]
    fn inverted_faders_and_pitch_bends() {
        let mut f = b("pitch 1", "deck.A.tempo");
        f.invert = true;
        let mut t = tr(vec![f]);
        assert_eq!(t.input(Msg::Pitch { ch: 1, value: 16383 }), vec![act("deck.A.tempo", Input::Value(-1.0))]);
        assert_eq!(t.input(Msg::Pitch { ch: 1, value: 0 }), vec![act("deck.A.tempo", Input::Value(1.0))]);
    }

    #[test]
    fn buttons_with_a_value_set_it_and_several_bindings_fire_in_order() {
        let mut size = b("note 8 0x64", "deck.A.loop.size");
        size.value = Some(7.0);
        let mut t = tr(vec![size, b("note 8 0x64", "deck.A.loop.auto")]);
        assert_eq!(
            t.input(Msg::Note { ch: 8, note: 0x64, vel: 127 }),
            vec![act("deck.A.loop.size", Input::Choice(7)), act("deck.A.loop.auto", Input::Press)]
        );
        assert_eq!(t.input(Msg::Note { ch: 8, note: 0x64, vel: 0 }), vec![]);
    }

    #[test]
    fn shift_picks_the_bindings_that_fire() {
        let mut del = b("note 1 0x00", "deck.A.hotcue.1.delete");
        del.shift = Some(true);
        let mut hot = b("note 1 0x00", "deck.A.hotcue.1");
        hot.shift = Some(false);
        let mut t = tr(vec![b("note 1 0x3F", "shift"), hot, del]);
        let pad = |v| Msg::Note { ch: 1, note: 0, vel: v };
        assert_eq!(t.input(pad(127)), vec![act("deck.A.hotcue.1", Input::Press)]);
        assert_eq!(t.input(pad(0)), vec![act("deck.A.hotcue.1", Input::Release)]);
        t.input(Msg::Note { ch: 1, note: 0x3F, vel: 127 });
        assert_eq!(t.input(pad(127)), vec![act("deck.A.hotcue.1.delete", Input::Press)]);
        // Shift let go before the pad: the pad's release still reaches what it pressed.
        t.input(Msg::Note { ch: 1, note: 0x3F, vel: 0 });
        let out = t.input(pad(0));
        assert!(out.contains(&act("deck.A.hotcue.1.delete", Input::Release)), "{out:?}");
    }

    #[test]
    fn encoders_step_between_two_actions_or_move_a_value() {
        let mut browse = b("cc 7 0x40", "step:app.browse_down:app.browse_up");
        browse.rel = Some(Rel::Twos);
        let mut trim = b("cc 1 0x50", "mixer.A.trim");
        trim.rel = Some(Rel::Offset);
        let mut t = tr(vec![browse, trim]);
        assert_eq!(
            t.input(Msg::Cc { ch: 7, cc: 0x40, value: 1 }),
            vec![act("app.browse_down", Input::Press), act("app.browse_down", Input::Release)]
        );
        assert_eq!(t.input(Msg::Cc { ch: 7, cc: 0x40, value: 127 })[0], act("app.browse_up", Input::Press));
        let up = t.input(Msg::Cc { ch: 1, cc: 0x50, value: 66 });
        let Out::Action { input: Input::Value(v), .. } = up[0] else { panic!() };
        assert!(v > 0.0 && v < 1.5, "{v}");
        let Out::Action { input: Input::Value(w), .. } = t.input(Msg::Cc { ch: 1, cc: 0x50, value: 62 })[0] else {
            panic!()
        };
        assert!(w.abs() < 1e-4, "{w}");
    }

    #[test]
    fn jog_wheels_send_their_steps() {
        let mut t = tr(vec![
            b("note 1 0x36", "jog.A.touch"),
            b("cc 1 0x22", "jog.A"),
            b("cc 1 0x21", "jog.A.bend"),
            b("cc 2 0x29", "jog.B.search"),
        ]);
        assert_eq!(
            t.input(Msg::Note { ch: 1, note: 0x36, vel: 127 }),
            vec![Out::Jog { deck: 0, event: JogEvent::Touch(true) }]
        );
        assert_eq!(
            t.input(Msg::Cc { ch: 1, cc: 0x22, value: 66 }),
            vec![Out::Jog { deck: 0, event: JogEvent::Turn(2) }]
        );
        assert_eq!(
            t.input(Msg::Cc { ch: 1, cc: 0x21, value: 63 }),
            vec![Out::Jog { deck: 0, event: JogEvent::Bend(-1) }]
        );
        assert_eq!(
            t.input(Msg::Cc { ch: 2, cc: 0x29, value: 65 }),
            vec![Out::Jog { deck: 1, event: JogEvent::Search(1) }]
        );
    }

    /// Turns the platter at `turns_per_second` for `seconds`, 2 ms per message, ticking
    /// every 4 ms, and returns the scratch speeds it sent.
    fn spin(p: &mut Platter, turns_per_second: f64, from: f64, seconds: f64, playing: bool) -> Vec<f64> {
        let ticks_per_message = turns_per_second * 720.0 * 0.002;
        let mut owed = 0.0;
        let mut speeds = vec![];
        let mut t = from;
        let mut i = 0;
        while t < from + seconds {
            owed += ticks_per_message;
            let whole = owed.trunc();
            owed -= whole;
            if whole != 0.0 {
                p.event(JogEvent::Turn(whole as i32), t, playing);
            }
            if i % 2 == 1 {
                for o in p.tick(t) {
                    if let PlatterOut::ScratchSpeed(s) = o {
                        speeds.push(s);
                    }
                }
            }
            t += 0.002;
            i += 1;
        }
        speeds
    }

    #[test]
    fn a_touched_platter_holds_then_scratches_at_the_speed_of_the_hand() {
        let mut p = Platter::new(720.0);
        assert_eq!(
            p.event(JogEvent::Touch(true), 0.0, true),
            vec![PlatterOut::ScratchStart, PlatterOut::ScratchSpeed(0.0)]
        );
        // Turning it at record speed plays at normal speed.
        let speeds = spin(&mut p, PLATTER_TURNS_PER_SECOND, 0.0, 0.3, true);
        let last = *speeds.last().unwrap();
        assert!((last - 1.0).abs() < 0.05, "{last}");
        // Twice as fast backwards.
        let speeds = spin(&mut p, -2.0 * PLATTER_TURNS_PER_SECOND, 0.3, 0.3, true);
        let last = *speeds.last().unwrap();
        assert!((last + 2.0).abs() < 0.1, "{last}");
        // Held still, it stops.
        let mut out = vec![];
        for k in 0..20 {
            out.extend(p.tick(0.6 + k as f64 * 0.004));
        }
        assert_eq!(out.last(), Some(&PlatterOut::ScratchSpeed(0.0)));
        // Letting go of a playing deck ends the scratch.
        assert_eq!(p.event(JogEvent::Touch(false), 0.7, true), vec![PlatterOut::ScratchEnd]);
        assert!(!p.scratching());
    }

    #[test]
    fn the_rim_bends_a_playing_deck_and_lets_go() {
        let mut p = Platter::new(720.0);
        assert_eq!(p.event(JogEvent::Bend(4), 0.0, true), vec![]);
        let out = p.tick(0.004);
        let [PlatterOut::Nudge(n)] = out[..] else { panic!("{out:?}") };
        assert!(n > 0.0 && n <= 1.0, "{n}");
        // Turning the top without touching it bends too.
        assert_eq!(p.event(JogEvent::Turn(-4), 0.01, true), vec![]);
        let out = p.tick(0.014);
        let [PlatterOut::Nudge(n)] = out[..] else { panic!("{out:?}") };
        assert!(n < 0.0, "{n}");
        assert_eq!(p.tick(0.2), vec![PlatterOut::Nudge(0.0)]);
        assert_eq!(p.tick(0.3), vec![]);
    }

    #[test]
    fn turning_a_stopped_deck_moves_through_it_and_stops_by_itself() {
        let mut p = Platter::new(720.0);
        assert_eq!(p.event(JogEvent::Turn(3), 0.0, false), vec![PlatterOut::ScratchStart]);
        let speeds = spin(&mut p, PLATTER_TURNS_PER_SECOND, 0.002, 0.1, false);
        assert!(!speeds.is_empty());
        let out: Vec<_> = (0..40).flat_map(|k| p.tick(0.2 + k as f64 * 0.004)).collect();
        assert_eq!(out.last(), Some(&PlatterOut::ScratchEnd));
        // Search goes much faster than the hand.
        let mut p = Platter::new(720.0);
        p.event(JogEvent::Search(2), 0.0, true);
        let mut q = Platter::new(720.0);
        q.event(JogEvent::Turn(2), 0.0, false);
        let fast =
            p.tick(0.004).into_iter().find_map(|o| if let PlatterOut::ScratchSpeed(s) = o { Some(s) } else { None });
        let slow =
            q.tick(0.004).into_iter().find_map(|o| if let PlatterOut::ScratchSpeed(s) = o { Some(s) } else { None });
        assert!(fast.unwrap() > 5.0 * slow.unwrap());
    }

    #[test]
    fn learning_tells_buttons_faders_and_encoders_apart() {
        let learn = |msgs: &[Msg]| {
            let mut l = Learner::default();
            for m in msgs {
                l.feed(*m);
            }
            l.finish().unwrap()
        };
        let note = learn(&[Msg::Note { ch: 1, note: 5, vel: 127 }, Msg::Note { ch: 1, note: 5, vel: 0 }]);
        assert!(note.button && note.src == Src::note(1, 5));
        let sweep: Vec<Msg> = (20..60).map(|v| Msg::Cc { ch: 1, cc: 0x13, value: v }).collect();
        let fader = learn(&sweep);
        assert!(!fader.button && fader.rel.is_none() && fader.lsb.is_none());
        let hi_res: Vec<Msg> = (20..40)
            .flat_map(|v| [Msg::Cc { ch: 1, cc: 0x13, value: v }, Msg::Cc { ch: 1, cc: 0x33, value: (v * 3) % 128 }])
            .collect();
        assert_eq!(learn(&hi_res).lsb, Some(Src::cc(1, 0x33)));
        let enc = learn(&[65, 65, 66, 65].map(|v| Msg::Cc { ch: 1, cc: 0x40, value: v }));
        assert_eq!(enc.rel, Some(Rel::Offset));
        let enc = learn(&[1, 1, 2, 127].map(|v| Msg::Cc { ch: 1, cc: 0x40, value: v }));
        assert_eq!(enc.rel, Some(Rel::Twos));
        let cc_button = learn(&[127, 0].map(|v| Msg::Cc { ch: 1, cc: 0x40, value: v }));
        assert!(cc_button.button && cc_button.rel.is_none());
        // Other controls touched by accident are ignored.
        let first = learn(&[Msg::Note { ch: 1, note: 5, vel: 127 }, Msg::Cc { ch: 2, cc: 9, value: 3 }]);
        assert_eq!(first.src, Src::note(1, 5));
    }

    #[test]
    fn learned_controls_replace_what_was_there() {
        let mut m = Mapping::empty("x");
        m.controls = vec![b("note 1 1", "deck.A.play"), b("note 1 2", "deck.A.cue")];
        let m = m.with_learned(&[b("note 1 1", "deck.A.sync"), b("note 1 9", "deck.A.cue")]);
        let pairs: Vec<String> = m.controls.iter().map(|c| format!("{} {}", c.src, c.target)).collect();
        assert_eq!(pairs, ["note 1 0x01 deck.A.sync", "note 1 0x09 deck.A.cue"]);
    }

    #[test]
    fn lights_show_states_and_levels() {
        let l = Light { dst: Src::note(1, 0x0B), state: "deck.A.playing".into(), on: 127, off: 0 };
        assert_eq!(l.message(1.0), [0x90, 0x0B, 127]);
        assert_eq!(l.message(0.0), [0x90, 0x0B, 0]);
        let m = Light { dst: Src::cc(1, 2), state: "deck.A.meter".into(), on: 127, off: 0 };
        assert_eq!(m.message(0.5), [0xB0, 2, 64]);
        assert_eq!(light_pattern("deck.B.hotcue.3"), Some("deck.X.hotcue.N"));
        assert_eq!(light_pattern("deck.B.hotcue.9"), None);
        assert_eq!(light_pattern("mixer.C.cue"), Some("mixer.X.cue"));
        assert_eq!(light_pattern("deck.A.bogus"), None);
    }

    #[test]
    fn mappings_round_trip_and_report_problems() {
        let json = r#"{"name":"Test","ports":["Test"],"controls":[
            {"in":"note 1 0x0B","do":"deck.A.play"},
            {"in":"cc 1 0x13","lsb":"cc 1 0x33","do":"mixer.A.fader"},
            {"in":"cc 7 0x40","rel":"twos","do":"step:app.browse_down:app.browse_up"},
            {"in":"note 1 0x36","do":"jog.A.touch"},
            {"in":"note 1 0x40","do":"deck.Z.play"}],
            "lights":[{"out":"note 1 0x0B","state":"deck.A.playing"},{"out":"note 1 1","state":"deck.A.colour"}]}"#;
        let m: Mapping = serde_json::from_str(json).unwrap();
        assert_eq!(m.jog_ticks, 720.0);
        assert_eq!(m.controls[1].lsb, Some(Src::cc(1, 0x33)));
        let back: Mapping = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let problems = m.check(&reg());
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("deck.Z.play"));
        assert!(problems[1].contains("deck.A.colour"));
        assert!(m.matches_port("DDJ Test MIDI 1"));
        assert!(!m.matches_port("Other"));
    }

    #[test]
    fn the_flx4_plays_mixes_loops_and_scratches() {
        let m = built_in().into_iter().find(|m| m.matches_port("DDJ-FLX4 MIDI 1")).unwrap();
        let mut t = Translator::new(m, &reg());
        let msg = |bytes: &[u8]| parse(bytes).unwrap();
        assert_eq!(t.input(msg(&[0x91, 0x0B, 0x7F])), vec![act("deck.B.play", Input::Press)]);
        // The crossfader all the way left, coarse then fine half.
        assert_eq!(t.input(msg(&[0xB6, 0x1F, 0x00])), vec![]);
        assert_eq!(t.input(msg(&[0xB6, 0x3F, 0x00])), vec![act("mixer.crossfader", Input::Value(-1.0))]);
        // Beat loop pad 5 (deck 1): a 4-beat loop.
        assert_eq!(
            t.input(msg(&[0x97, 0x64, 0x7F])),
            vec![act("deck.A.loop.size", Input::Choice(7)), act("deck.A.loop.auto", Input::Set(true))]
        );
        // Shifted hot cue pad on deck 2 deletes.
        assert_eq!(t.input(msg(&[0x9A, 0x02, 0x7F])), vec![act("deck.B.hotcue.3.delete", Input::Press)]);
        // Beat jump pad 4: two beats forward.
        assert_eq!(
            t.input(msg(&[0x97, 0x23, 0x7F])),
            vec![act("deck.A.beatjump.size", Input::Choice(1)), act("deck.A.beatjump.fwd", Input::Press)]
        );
        // The browse knob and the load buttons.
        assert_eq!(t.input(msg(&[0xB6, 0x40, 0x01]))[0], act("app.browse_down", Input::Press));
        assert_eq!(t.input(msg(&[0x96, 0x47, 0x7F])), vec![act("deck.B.load", Input::Press)]);
        // The jog wheel: touch, turn, the rim, and Shift's search.
        assert_eq!(t.input(msg(&[0x90, 0x36, 0x7F])), vec![Out::Jog { deck: 0, event: JogEvent::Touch(true) }]);
        assert_eq!(t.input(msg(&[0xB0, 0x22, 0x3E])), vec![Out::Jog { deck: 0, event: JogEvent::Turn(-2) }]);
        assert_eq!(t.input(msg(&[0xB1, 0x21, 0x41])), vec![Out::Jog { deck: 1, event: JogEvent::Bend(1) }]);
        assert_eq!(t.input(msg(&[0xB1, 0x29, 0x41])), vec![Out::Jog { deck: 1, event: JogEvent::Search(1) }]);
        // The tempo fader at the top plays slower.
        t.input(msg(&[0xB0, 0x00, 0x00]));
        assert_eq!(t.input(msg(&[0xB0, 0x20, 0x00])), vec![act("deck.A.tempo", Input::Value(-1.0))]);
    }

    #[test]
    fn built_in_mappings_name_only_real_controls() {
        let registry = reg();
        for (file, json) in BUILT_IN {
            let m: Mapping = serde_json::from_str(json).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(!m.ports.is_empty(), "{file}: no port names");
            assert_eq!(m.check(&registry), Vec::<String>::new(), "{file}");
            // Every input is bound once for each shift state.
            let mut seen = std::collections::HashSet::new();
            for c in &m.controls {
                if let Target::Action(id) = &c.target
                    && c.value.is_none()
                {
                    assert!(seen.insert((c.src, c.shift, id.clone())), "{file}: {} twice", c.src);
                }
            }
        }
    }
}
