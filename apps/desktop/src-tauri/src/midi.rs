//! DJ controllers: a thread that connects them as they are plugged in, plays what they
//! send and keeps their lights in step. The rules are in `mixit-core::midi` and
//! `mixit-host::midi`; this file routes what they ask for.
//!
//! Engine actions go straight to the engine (a controller must not wait for the UI), and
//! the UI hears about them afterwards ("midi" events with `sent`) so its mixer view moves
//! too. What only the app can do goes to the UI instead, exactly as a key press would:
//! `app.*` (browsing the library), loading a deck, recording, setting a hot cue on an
//! empty pad (it is saved with the track) and deleting one, key sync and grid edits.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use mixit_core::midi::{Binding, Input, Mapping};
use mixit_engine::actions::{ActionError, ActionInput};
use mixit_host::midi::{DeviceInfo, Hub, HubOut, LightContext, Ports, engine_input, jog_command, light_level};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio::DECKS;
use crate::state::AppState;

/// Where the controls taught by moving them are kept, per mapping name.
const LEARNED_KEY: &str = "controllers.v1";
const TICK: Duration = Duration::from_millis(4);
/// Lights are sent about 30 times a second, and ports looked for every second.
const LIGHTS_EVERY: f64 = 0.033;
const SCAN_EVERY: f64 = 1.0;

pub enum Request {
    Learn {
        target: String,
        shift: Option<bool>,
    },
    CancelLearn,
    Forget {
        name: String,
        control: Option<String>,
    },
    /// Lights off before MixIt quits; answered when done.
    Quit(Sender<()>),
}

/// The thread's side of the app state.
pub struct MidiLink {
    tx: Sender<Request>,
    rx: Mutex<Option<Receiver<Request>>>,
    status: Mutex<MidiStatus>,
}

impl Default for MidiLink {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        MidiLink { tx, rx: Mutex::new(Some(rx)), status: Mutex::new(MidiStatus::default()) }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MidiStatus {
    pub enabled: bool,
    pub devices: Vec<DeviceInfo>,
    /// The control being learned (a registry id, or `jog.A` and the like).
    pub learning: Option<String>,
    /// Controllers that would not open, with why (another app may be using them).
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MidiAction {
    id: String,
    input: ActionInput,
    /// The engine has it already; the UI only mirrors it.
    sent: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LearnedDto {
    target: String,
    control: String,
    device: String,
}

pub fn spawn(app: AppHandle) {
    let _ = std::thread::Builder::new().name("mixit-midi".into()).spawn(move || run(app));
}

/// The mappings MixIt ships, then any the person put in the Controllers folder (a file
/// there with the same name replaces the built-in one).
fn mappings(folder: &Path) -> Vec<Mapping> {
    let mut out = mixit_core::midi::built_in();
    if let Ok(dir) = std::fs::read_dir(folder) {
        for e in dir.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| Mapping::from_json(&s)) {
                    Ok(m) => {
                        out.retain(|o| o.name != m.name);
                        out.insert(0, m);
                    }
                    Err(e) => eprintln!("controller mapping {}: {e}", p.display()),
                }
            }
        }
    }
    out
}

fn load_learned(state: &AppState) -> HashMap<String, Vec<Binding>> {
    state
        .library
        .lock()
        .setting(LEARNED_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_learned(state: &AppState, learned: &HashMap<String, Vec<Binding>>) {
    if let Ok(json) = serde_json::to_string(learned) {
        let _ = state.library.lock().set_setting(LEARNED_KEY, &json);
    }
}

/// Actions only the app can carry out, as a key press would reach them.
fn for_the_app(state: &AppState, id: &str, input: Input) -> bool {
    let p: Vec<&str> = id.split('.').collect();
    match p.as_slice() {
        ["app", ..] | ["global", "record"] | ["mic", "record"] => true,
        ["deck", _, "load"] => true,
        ["deck", _, "hotcue", _, "delete"] => true,
        // Setting a hot cue on an empty pad: the app saves it with the track.
        ["deck", l, "hotcue", n] if input == Input::Press => {
            let deck = l.bytes().next().map(|b| b.wrapping_sub(b'A') as usize).unwrap_or(usize::MAX);
            let slot = n.parse::<u8>().ok().and_then(|n| n.checked_sub(1));
            let decks = state.decks.lock();
            match (decks.get(deck).and_then(|d| d.as_ref()), slot) {
                (Some(d), Some(s)) => !d.info.detail.cues.iter().any(|c| c.role == "hot" && c.slot == Some(s)),
                _ => false,
            }
        }
        _ => false,
    }
}

fn run(app: AppHandle) {
    let state = app.state::<AppState>();
    let Some(requests) = state.midi.rx.lock().take() else { return };
    let registry = mixit_core::actions::registry(DECKS, 8);
    let folder = state.paths.controllers.clone();
    let mut known = mappings(&folder);
    let mut hub = Hub::new(registry, DECKS, known.clone(), load_learned(&state));
    let mut ports = Ports::new();
    let start = Instant::now();
    let mut next_scan = 0.0;
    let mut next_lights = 0.0;
    let mut force_lights = false;
    let mut enabled = true;
    let mut errors: Vec<String> = vec![];
    let mut playing = [false; DECKS];
    let mut status_dirty = true;
    loop {
        std::thread::sleep(TICK);
        let now = start.elapsed().as_secs_f64();
        let mut outs: Vec<HubOut> = vec![];

        for r in requests.try_iter() {
            match r {
                Request::Learn { target, shift } => {
                    if let Err(e) = hub.learn(&target, shift) {
                        let _ = app.emit("error", e);
                    }
                    status_dirty = true;
                }
                Request::CancelLearn => {
                    hub.cancel_learn();
                    status_dirty = true;
                }
                Request::Forget { name, control } => {
                    if let Err(e) = hub.forget(&name, control.as_deref()) {
                        let _ = app.emit("error", e);
                    }
                    save_learned(&state, hub.learned());
                    force_lights = true;
                    status_dirty = true;
                }
                Request::Quit(done) => {
                    for (id, _) in hub.device_ids() {
                        for o in hub.lights_off(id) {
                            if let HubOut::Send { device, bytes } = o {
                                ports.send(device, &bytes);
                            }
                        }
                    }
                    let _ = done.send(());
                    return;
                }
            }
        }

        if now >= next_scan {
            next_scan = now + SCAN_EVERY;
            let want = state.settings.lock().midi;
            if want != enabled {
                enabled = want;
                status_dirty = true;
                if !enabled {
                    for (id, _) in hub.device_ids() {
                        for o in hub.lights_off(id) {
                            if let HubOut::Send { device, bytes } = o {
                                ports.send(device, &bytes);
                            }
                        }
                    }
                    for id in ports.close_all() {
                        outs.extend(hub.detach(id));
                    }
                    errors.clear();
                }
            }
            if enabled {
                let scan = ports.scan(&known);
                if !scan.added.is_empty() {
                    // A mapping file added since MixIt started counts too.
                    known = mappings(&folder);
                    hub.set_mappings(known.clone());
                    for (id, port) in &scan.added {
                        outs.extend(hub.attach(*id, port, now));
                    }
                    force_lights = true;
                }
                for id in &scan.removed {
                    outs.extend(hub.detach(*id));
                }
                for (port, e) in &scan.errors {
                    errors.push(format!("{port}: {e}"));
                }
                if !scan.added.is_empty() || !scan.removed.is_empty() || !scan.errors.is_empty() {
                    status_dirty = true;
                }
            }
        }

        for (id, bytes) in ports.received().collect::<Vec<_>>() {
            outs.extend(hub.input(id, &bytes, now, &playing));
        }
        let was_learning = hub.learning().is_some();
        outs.extend(hub.tick(now));
        if was_learning && hub.learning().is_none() {
            status_dirty = true;
        }

        // Route what the controllers asked for.
        let mut to_ui: Vec<MidiAction> = vec![];
        let mut engine: Vec<mixit_engine::Command> = vec![];
        for o in outs {
            match o {
                HubOut::Send { device, bytes } => ports.send(device, &bytes),
                HubOut::Jog { deck, out } => engine.push(jog_command(deck, out)),
                HubOut::Learned { device, binding } => {
                    save_learned(&state, hub.learned());
                    let name = hub.device_name(device).unwrap_or_default();
                    let _ = app.emit(
                        "midi-learned",
                        LearnedDto {
                            target: binding.target.to_string(),
                            control: binding.src.to_string(),
                            device: name,
                        },
                    );
                    force_lights = true;
                    status_dirty = true;
                }
                HubOut::Action { id, input } => {
                    let ei = engine_input(input);
                    if for_the_app(&state, &id, input) {
                        to_ui.push(MidiAction { id, input: ei, sent: false });
                        continue;
                    }
                    let res = state.audio.lock().dispatcher.dispatch(&id, ei);
                    match res {
                        Ok(cmds) => {
                            engine.extend(cmds);
                            to_ui.push(MidiAction { id, input: ei, sent: true });
                        }
                        Err(ActionError::NotEngine(_)) => to_ui.push(MidiAction { id, input: ei, sent: false }),
                        Err(_) => {}
                    }
                }
            }
        }
        if !engine.is_empty() {
            let mut a = state.audio.lock();
            for c in engine {
                a.send(c);
            }
        }
        if !to_ui.is_empty() {
            let _ = app.emit("midi", coalesce(to_ui));
        }

        if now >= next_lights || force_lights {
            next_lights = now + LIGHTS_EVERY;
            let (tele, sr) = {
                let mut a = state.audio.lock();
                (*a.ctl.telemetry(), a.sample_rate)
            };
            for (d, p) in playing.iter_mut().enumerate() {
                *p = tele.decks[d].playing;
            }
            let hot: Vec<u16> = state
                .decks
                .lock()
                .iter()
                .map(|d| {
                    d.as_ref().map_or(0, |d| {
                        d.info
                            .detail
                            .cues
                            .iter()
                            .filter(|c| c.role == "hot")
                            .filter_map(|c| c.slot)
                            .filter(|s| *s < 16)
                            .fold(0u16, |m, s| m | (1 << s))
                    })
                })
                .collect();
            let toggles: HashMap<String, bool> = {
                let a = state.audio.lock();
                (0..DECKS)
                    .map(|d| format!("mixer.{}.cue", (b'A' + d as u8) as char))
                    .map(|id| {
                        let on = a.dispatcher.toggle_state(&id);
                        (id, on)
                    })
                    .collect()
            };
            let toggle = |id: &str| toggles.get(id).copied().unwrap_or(false);
            let ctx = LightContext {
                decks: &tele.decks[..DECKS],
                sample_rate: sr,
                hot_cues: &hot,
                toggle: &toggle,
                blink: (now * 2.0) as u64 % 2 == 0,
            };
            let level = |s: &str| light_level(s, &ctx);
            for o in hub.lights(&level, force_lights) {
                if let HubOut::Send { device, bytes } = o {
                    ports.send(device, &bytes);
                }
            }
            force_lights = false;
        }

        if status_dirty {
            status_dirty = false;
            let s = MidiStatus { enabled, devices: hub.devices(), learning: hub.learning(), errors: errors.clone() };
            *state.midi.status.lock() = s.clone();
            let _ = app.emit("midi-devices", s);
        }
    }
}

/// One message per control per tick: a fader sends many values in 4 ms, the UI needs
/// only the last.
fn coalesce(actions: Vec<MidiAction>) -> Vec<MidiAction> {
    let mut out: Vec<MidiAction> = Vec::with_capacity(actions.len());
    for a in actions {
        if matches!(a.input, ActionInput::Value(_))
            && let Some(prev) = out.iter_mut().rev().find(|p| p.id == a.id && p.sent == a.sent)
            && matches!(prev.input, ActionInput::Value(_))
        {
            prev.input = a.input;
            continue;
        }
        out.push(a);
    }
    out
}

/// Controllers connected now, with their mappings and what was learned on them.
#[tauri::command]
pub fn midi_status(state: State<'_, AppState>) -> MidiStatus {
    state.midi.status.lock().clone()
}

/// Learns the next control moved on a controller: it will drive `target` (a control's
/// id, or `jog.A`, `jog.A.touch`, `jog.A.bend`, `jog.A.search`, `shift`).
#[tauri::command]
pub fn midi_learn(state: State<'_, AppState>, target: String, shift: Option<bool>) {
    let _ = state.midi.tx.send(Request::Learn { target, shift });
}

#[tauri::command]
pub fn midi_learn_cancel(state: State<'_, AppState>) {
    let _ = state.midi.tx.send(Request::CancelLearn);
}

/// Forgets one learned control (`control` as `"note 1 0x0B"`), or every one, on the
/// controller mapping called `name`.
#[tauri::command]
pub fn midi_forget(state: State<'_, AppState>, name: String, control: Option<String>) {
    let _ = state.midi.tx.send(Request::Forget { name, control });
}

/// Turns the controllers' lights off before MixIt quits.
pub fn quit(app: &AppHandle) {
    let (tx, rx) = crossbeam_channel::bounded(1);
    if app.state::<AppState>().midi.tx.send(Request::Quit(tx)).is_ok() {
        let _ = rx.recv_timeout(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faders_reach_the_ui_once_a_tick() {
        let a = |id: &str, v: f64, sent: bool| MidiAction { id: id.into(), input: ActionInput::Value(v), sent };
        let p = |id: &str| MidiAction { id: id.into(), input: ActionInput::Press, sent: true };
        let out = coalesce(vec![
            a("mixer.A.fader", 0.1, true),
            a("mixer.A.fader", 0.2, true),
            p("deck.A.play"),
            a("mixer.A.fader", 0.3, true),
        ]);
        let ids: Vec<String> = out.iter().map(|m| format!("{} {:?}", m.id, m.input)).collect();
        assert_eq!(ids, ["mixer.A.fader Value(0.3)", "deck.A.play Press"]);
    }
}
