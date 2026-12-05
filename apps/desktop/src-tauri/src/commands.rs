//! The commands the UI calls (`invoke("name", {...})`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use mixit_core::{DeckId, Key};
use mixit_engine::actions::{ActionError, ActionInput};
use mixit_engine::{
    Command, CueKind as EngineCue, DeckCommand, DeckTrack, HotCue, PreviewCommand, PreviewRoute, TrackAudio,
};
use mixit_library::suggest::{EnergyDirection, SuggestOptions};
use mixit_library::{Cue, CueKind, Library, PlaylistKind, TrackEdit};
use mixit_project::MixProject;
use mixit_project::automix::{AutomixOptions, TempoPolicy};
use mixit_project::transition::TransitionKind;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio::{Audio, DECKS};
use crate::dto::*;
use crate::sampler::{PadInfo, PadPatch, PadSource};
use crate::state::{AppState, LoadedDeck, Recording, Settings};

type R<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn deck_id(deck: u8) -> R<DeckId> {
    if (deck as usize) < DECKS { Ok(DeckId(deck)) } else { Err(format!("no deck {deck}")) }
}

// ------------------------------------------------------------------------- app

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: &'static str,
    /// The commit this copy was built from ("" outside a git checkout).
    pub built_from: &'static str,
    pub db_path: String,
    pub recordings_dir: String,
    pub projects_dir: String,
    pub audio: AudioStatus,
    pub settings: Settings,
    pub registry: Vec<mixit_core::actions::ActionSpec>,
    pub transitions: Vec<TransitionInfo>,
    pub fx_types: Vec<&'static str>,
    pub decks: Vec<Option<DeckInfo>>,
    pub kit: Vec<crate::sampler::KitSoundDto>,
    pub pads: Vec<crate::sampler::PadInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransitionInfo {
    pub id: String,
    pub name: &'static str,
    pub explain: &'static str,
    pub beats: f64,
}

fn transition_id(t: TransitionKind) -> String {
    format!("{t:?}").chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_lowercase() } else { c }).collect()
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        built_from: crate::update::BUILT_FROM,
        db_path: state.paths.db.to_string_lossy().into_owned(),
        recordings_dir: state.paths.recordings.to_string_lossy().into_owned(),
        projects_dir: state.paths.projects.to_string_lossy().into_owned(),
        audio: state.audio.lock().status.clone(),
        settings: state.settings.lock().clone(),
        registry: mixit_core::actions::registry(DECKS, crate::sampler::PADS),
        transitions: TransitionKind::ALL
            .iter()
            .map(|&t| TransitionInfo {
                id: transition_id(t),
                name: t.name(),
                explain: t.explain(),
                beats: t.default_beats(),
            })
            .collect(),
        fx_types: mixit_core::actions::FX_TYPES.to_vec(),
        decks: state.decks.lock().iter().map(|d| d.as_ref().map(|d| d.info.clone())).collect(),
        kit: crate::sampler::kit_list(),
        pads: state.pads.lock().clone(),
    }
}

/// Runs a registry action. App-level actions the engine does not handle (key sync and
/// grid edits) are done here; `app.*` actions are the UI's and are accepted silently.
#[tauri::command]
pub fn action(app: AppHandle, state: State<'_, AppState>, id: String, input: ActionInput) -> R<()> {
    let res = state.audio.lock().dispatcher.dispatch(&id, input);
    match res {
        Ok(cmds) => {
            let mut a = state.audio.lock();
            for c in cmds {
                a.send(c);
            }
            Ok(())
        }
        Err(ActionError::NotEngine(_)) => {
            if !matches!(input, ActionInput::Press) {
                return Ok(());
            }
            let parts: Vec<&str> = id.split('.').collect();
            match parts.as_slice() {
                ["deck", d, "key_sync"] => key_sync(&state, deck_letter(d)?),
                ["deck", d, "grid", op] => grid_edit(&app, &state, deck_letter(d)?, op),
                _ => Ok(()),
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

/// A channel's (`channel` 0..3) or the master's (`None`) studio strip settings.
#[tauri::command]
pub fn studio_get(state: State<'_, AppState>, channel: Option<u8>) -> R<mixit_engine::view::StudioDto> {
    let a = state.audio.lock();
    Ok(mixit_engine::view::studio_dto(&a.dispatcher.studio(channel.map(usize::from))))
}

/// Replaces a channel's or the master's studio strip settings (detailed editor, presets).
#[tauri::command]
pub fn studio_set(state: State<'_, AppState>, channel: Option<u8>, settings: mixit_engine::view::StudioDto) -> R<()> {
    let s = mixit_engine::view::studio_settings(&settings);
    let mut a = state.audio.lock();
    let c = a.dispatcher.set_studio(channel.map(usize::from), s);
    a.send(c);
    Ok(())
}

/// Chooses what the spectrum analyser shows: "off", "master" or a channel number.
#[tauri::command]
pub fn scope_set(state: State<'_, AppState>, source: String) -> R<()> {
    use mixit_engine::ScopeSource;
    let src = match source.as_str() {
        "off" => ScopeSource::Off,
        "master" => ScopeSource::Master,
        n => ScopeSource::Channel(n.parse::<usize>().map_err(|_| "bad scope source")?.min(DECKS - 1)),
    };
    let mut a = state.audio.lock();
    a.scope = src;
    a.send(Command::Mixer(mixit_engine::MixerCommand::SetScope(src)));
    Ok(())
}

fn deck_letter(d: &str) -> R<usize> {
    let c = d.chars().next().ok_or("bad deck")?;
    let i = (c as u8).wrapping_sub(b'A') as usize;
    if i < DECKS { Ok(i) } else { Err(format!("no deck {d}")) }
}

/// Shifts this deck's key to the nearest one compatible with the master (or the other
/// playing deck).
fn key_sync(state: &AppState, deck: usize) -> R<()> {
    let tele = *state.audio.lock().ctl.telemetry();
    let decks = state.decks.lock();
    let mine = decks[deck].as_ref().and_then(|d| d.info.detail.key.as_ref()).map(|k| Key::from_index(k.index));
    let other = (0..DECKS)
        .filter(|&i| i != deck && tele.decks[i].loaded)
        .max_by_key(|&i| (tele.decks[i].master, tele.decks[i].playing))
        .and_then(|i| {
            let k = decks[i].as_ref()?.info.detail.key.as_ref()?;
            Some(Key::from_index(k.index).transposed(tele.decks[i].key_shift.round() as i32))
        });
    let (Some(mine), Some(target)) = (mine, other) else { return Err("both decks need an analysed key".into()) };
    let shift = mine.best_shift_to(target, 6).unwrap_or(0);
    drop(decks);
    let mut a = state.audio.lock();
    a.send(Command::Deck(DeckId(deck as u8), DeckCommand::SetKeylock(true)));
    a.send(Command::Deck(DeckId(deck as u8), DeckCommand::SetKeyShift(shift as f32)));
    Ok(())
}

fn grid_edit(app: &AppHandle, state: &AppState, deck: usize, op: &str) -> R<()> {
    let tele = *state.audio.lock().ctl.telemetry();
    let pos_frames = tele.decks[deck].position;
    let (track_id, grid) = {
        let mut decks = state.decks.lock();
        let d = decks[deck].as_mut().ok_or("no track on this deck")?;
        let engine_sr = d.sample_rate as f64;
        let g = &mut d.grid;
        if g.locked {
            return Err("The beat grid is locked. Unlock it in the track editor first.".into());
        }
        let gsr = g.sample_rate as f64;
        let at = pos_frames / engine_sr * gsr;
        match op {
            "set_downbeat" => g.set_downbeat(at),
            "halve" => g.scale_tempo(0.5).map_err(|e| format!("{e:?}"))?,
            "double" => g.scale_tempo(2.0).map_err(|e| format!("{e:?}"))?,
            "nudge_back" => g.nudge(-0.005 * gsr),
            "nudge_fwd" => g.nudge(0.005 * gsr),
            "warp" => g.add_warp_anchor(at).map_err(|_| {
                "A pin there would put beats out of order. Pin a beat closer to the play head.".to_string()
            })?,
            "unwarp" => g.remove_warp_anchor(at),
            _ => return Err(format!("unknown grid edit {op}")),
        }
        (d.track_id, g.clone())
    };
    state.library.lock().save_grid(track_id, &grid).map_err(err)?;
    let sr = state.audio.lock().sample_rate;
    state.audio.lock().send(Command::Deck(DeckId(deck as u8), DeckCommand::SetGrid(Arc::new(grid.resampled(sr)))));
    // Refresh the deck view (beat lines, BPM).
    let info = refresh_detail(state, deck)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

/// Edits the beat grid of the track on a deck and saves it to the library.
#[tauri::command]
pub fn grid_set(app: AppHandle, state: State<'_, AppState>, deck: u8, edit: mixit_core::GridEdit) -> R<()> {
    let deck = deck as usize;
    let (track_id, grid) = {
        let mut decks = state.decks.lock();
        let d = decks.get_mut(deck).and_then(|d| d.as_mut()).ok_or("no track on this deck")?;
        d.grid.apply_edit(&edit).map_err(|e| e.to_string())?;
        (d.track_id, d.grid.clone())
    };
    state.library.lock().save_grid(track_id, &grid).map_err(err)?;
    let sr = state.audio.lock().sample_rate;
    state.audio.lock().send(Command::Deck(DeckId(deck as u8), DeckCommand::SetGrid(Arc::new(grid.resampled(sr)))));
    let info = refresh_detail(&state, deck)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

/// Adds or replaces a memory cue (a named marker, not on a pad) at `seconds`.
#[tauri::command]
pub fn set_memory_cue(
    app: AppHandle,
    state: State<'_, AppState>,
    deck: u8,
    seconds: f64,
    label: String,
    color: Option<u32>,
) -> R<()> {
    save_cue(&state, deck, |cues| {
        cues.retain(|c| !(c.kind == CueKind::Memory && (c.seconds - seconds).abs() < 0.01));
        cues.push(Cue { kind: CueKind::Memory, slot: None, seconds, loop_seconds: None, color, label });
    })?;
    let info = refresh_detail(&state, deck as usize)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

#[tauri::command]
pub fn delete_memory_cue(app: AppHandle, state: State<'_, AppState>, deck: u8, seconds: f64) -> R<()> {
    save_cue(&state, deck, |cues| cues.retain(|c| !(c.kind == CueKind::Memory && (c.seconds - seconds).abs() < 0.01)))?;
    let info = refresh_detail(&state, deck as usize)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

pub fn refresh_detail(state: &AppState, deck: usize) -> R<DeckInfo> {
    let mut decks = state.decks.lock();
    let d = decks[deck].as_mut().ok_or("no track")?;
    let lib = state.library.lock();
    let t = lib.track(d.track_id).map_err(err)?;
    let a = lib.analysis(d.track_id).map_err(err)?;
    let cues = lib.cues(d.track_id).map_err(err)?;
    d.info.detail = TrackDetail::new(&t, a.as_ref(), Some(&d.grid), &cues);
    d.info.detail.grid_suggestion = crate::beats::suggestion(&lib, d.track_id);
    Ok(d.info.clone())
}

/// Puts a whole new grid on a deck's track: saved as the person's grid, and sent to
/// the engine.
pub fn replace_grid(state: &AppState, deck: usize, grid: mixit_core::Beatgrid) -> R<()> {
    let track_id = {
        let mut decks = state.decks.lock();
        let d = decks.get_mut(deck).and_then(|d| d.as_mut()).ok_or("no track on this deck")?;
        if d.grid.locked {
            return Err("The beat grid is locked. Unlock it in the track editor first.".into());
        }
        d.grid = grid.clone();
        d.track_id
    };
    state.library.lock().save_grid(track_id, &grid).map_err(err)?;
    replace_grid_unsaved(state, deck, grid)
}

/// Puts a grid on a deck without saving it (it is already the library's).
pub fn replace_grid_unsaved(state: &AppState, deck: usize, grid: mixit_core::Beatgrid) -> R<()> {
    if let Some(d) = state.decks.lock().get_mut(deck).and_then(|d| d.as_mut()) {
        d.grid = grid.clone();
    }
    let sr = state.audio.lock().sample_rate;
    state.audio.lock().send(Command::Deck(DeckId(deck as u8), DeckCommand::SetGrid(Arc::new(grid.resampled(sr)))));
    Ok(())
}

// ------------------------------------------------------------------------- decks

/// Loads a library track onto a deck (decoding happens off the UI thread).
#[tauri::command]
pub async fn load_track(app: AppHandle, deck: u8, track_id: i64) -> R<DeckInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let info = load_track_blocking(&state, deck, track_id, None)?;
        let _ = app.emit("deck-loaded", &info);
        Ok(info)
    })
    .await
    .map_err(err)?
}

pub fn load_track_blocking(state: &AppState, deck: u8, track_id: i64, start_at: Option<f64>) -> R<DeckInfo> {
    let id = deck_id(deck)?;
    let (track, analysis, grid, cues) = {
        let lib = state.library.lock();
        let t = lib.track(track_id).map_err(err)?;
        let a = lib.analysis(track_id).map_err(err)?;
        let g = lib.grid(track_id).map_err(err)?;
        let c = lib.cues(track_id).map_err(err)?;
        (t, a, g, c)
    };
    if !track.path.is_file() {
        return Err(format!("file not found: {}", track.path.display()));
    }
    let sr = state.audio.lock().sample_rate;
    let cache = mixit_io::DecodeCache::new(&state.paths.cache).ok();
    let loaded = mixit_io::load_track(&track.path, sr, cache.as_ref()).map_err(err)?;
    // Unanalysed tracks get a quick analysis now so the deck can sync and show beats.
    let (analysis, grid) = match (analysis, grid) {
        (Some(a), g) => {
            let g = g.unwrap_or_else(|| a.grid.clone());
            (Some(a), g)
        }
        (None, _) => {
            let a = mixit_analysis::analyze(&loaded.data, sr, &mixit_analysis::AnalysisOptions::default());
            let lib = state.library.lock();
            let _ = lib.save_analysis(track_id, &a);
            let g = a.grid.clone();
            (Some(a), g)
        }
    };
    let track = state.library.lock().track(track_id).map_err(err)?;
    let srf = sr as f64;
    // Stems made earlier come with the track.
    let stems =
        mixit_io::StemCache::new(stem_dir(state)).ok().and_then(|c| c.get(&loaded.hash, sr, loaded.data.len() / 2));
    let mut dt = DeckTrack::new(Arc::new(TrackAudio::new(sr, loaded.data)), Arc::new(grid.resampled(sr)));
    dt.stems = stems.map(|s| Arc::new(stem_audio(s.parts)));
    dt.auto_gain_db = track.auto_gain_db.unwrap_or(0.0) as f32;
    let main = cues.iter().find(|c| c.kind == CueKind::Main).map(|c| c.seconds).or_else(|| {
        analysis
            .as_ref()
            .and_then(|a| a.cues.iter().find(|c| c.role == mixit_analysis::CueRole::Load).map(|c| c.seconds))
    });
    dt.cue = main.unwrap_or(0.0) * srf;
    for c in cues.iter().filter(|c| c.kind == CueKind::Hot) {
        if let Some(slot) = c.slot.filter(|s| (*s as usize) < mixit_engine::HOT_CUES) {
            dt.hot_cues[slot as usize] = Some(HotCue {
                frame: c.seconds * srf,
                kind: match c.loop_seconds {
                    Some(l) if l > 0.0 => EngineCue::Loop { length: l * srf },
                    _ => EngineCue::Point,
                },
                color: c.color.unwrap_or(0x3B82F6),
            });
        }
    }
    let token = state.token();
    dt.token = token;
    let mut detail = TrackDetail::new(&track, analysis.as_ref(), Some(&grid), &cues);
    detail.grid_suggestion = crate::beats::suggestion(&state.library.lock(), track_id);
    let info = DeckInfo { deck, token, detail, sample_rate: sr };
    {
        let mut a = state.audio.lock();
        a.send(Command::Deck(id, DeckCommand::Load(Box::new(dt))));
        let seek = start_at.unwrap_or(main.unwrap_or(0.0));
        a.send(Command::Deck(id, DeckCommand::Seek(seek * srf)));
    }
    state.decks.lock()[deck as usize] =
        Some(LoadedDeck { info: info.clone(), track_id, grid, sample_rate: sr, played: 0.0, logged: false });
    Ok(info)
}

#[tauri::command]
pub fn seek(state: State<'_, AppState>, deck: u8, seconds: f64) -> R<()> {
    let id = deck_id(deck)?;
    let mut a = state.audio.lock();
    let sr = a.sample_rate as f64;
    a.send(Command::Deck(id, DeckCommand::Seek(seconds.max(0.0) * sr)));
    Ok(())
}

/// Scratch / jog: `velocity` is playback speed while touching (1 = normal).
#[tauri::command]
pub fn scratch(state: State<'_, AppState>, deck: u8, phase: String, velocity: f64) -> R<()> {
    let id = deck_id(deck)?;
    let c = match phase.as_str() {
        "start" => DeckCommand::ScratchStart,
        "move" => DeckCommand::ScratchVelocity(velocity),
        _ => DeckCommand::ScratchEnd,
    };
    state.audio.lock().send(Command::Deck(id, c));
    Ok(())
}

fn save_cue(state: &AppState, deck: u8, f: impl FnOnce(&mut Vec<Cue>)) -> R<()> {
    let track_id = state.decks.lock()[deck as usize].as_ref().map(|d| d.track_id).ok_or("no track")?;
    let lib = state.library.lock();
    let mut cues = lib.cues(track_id).map_err(err)?;
    f(&mut cues);
    lib.set_cues(track_id, &cues).map_err(err)
}

/// Sets hot cue `slot` (0-based) at `seconds` (a loop cue when `loopSeconds` is set) and
/// saves it to the library.
#[tauri::command]
pub fn set_hot_cue(
    app: AppHandle,
    state: State<'_, AppState>,
    deck: u8,
    slot: u8,
    seconds: f64,
    loop_seconds: Option<f64>,
    color: Option<u32>,
    label: Option<String>,
) -> R<()> {
    let id = deck_id(deck)?;
    let color = color.unwrap_or(0x3B82F6);
    {
        let mut a = state.audio.lock();
        let sr = a.sample_rate as f64;
        let kind = match loop_seconds {
            Some(l) if l > 0.0 => EngineCue::Loop { length: l * sr },
            _ => EngineCue::Point,
        };
        a.send(Command::Deck(id, DeckCommand::SetHotCue { index: slot, frame: Some(seconds * sr), kind, color }));
    }
    save_cue(&state, deck, |cues| {
        cues.retain(|c| !(c.kind == CueKind::Hot && c.slot == Some(slot)));
        cues.push(Cue {
            kind: CueKind::Hot,
            slot: Some(slot),
            seconds,
            loop_seconds,
            color: Some(color),
            label: label.unwrap_or_default(),
        });
    })?;
    let info = refresh_detail(&state, deck as usize)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

#[tauri::command]
pub fn delete_hot_cue(app: AppHandle, state: State<'_, AppState>, deck: u8, slot: u8) -> R<()> {
    let id = deck_id(deck)?;
    state.audio.lock().send(Command::Deck(id, DeckCommand::DeleteHotCue(slot)));
    save_cue(&state, deck, |cues| cues.retain(|c| !(c.kind == CueKind::Hot && c.slot == Some(slot))))?;
    let info = refresh_detail(&state, deck as usize)?;
    let _ = app.emit("deck-loaded", &info);
    Ok(())
}

/// Moves the main cue point (and remembers it for the next load).
#[tauri::command]
pub fn set_main_cue(state: State<'_, AppState>, deck: u8, seconds: f64) -> R<()> {
    let id = deck_id(deck)?;
    {
        let mut a = state.audio.lock();
        let sr = a.sample_rate as f64;
        a.send(Command::Deck(id, DeckCommand::SetCuePoint(seconds * sr)));
    }
    save_cue(&state, deck, |cues| {
        cues.retain(|c| c.kind != CueKind::Main);
        cues.push(Cue {
            kind: CueKind::Main,
            slot: None,
            seconds,
            loop_seconds: None,
            color: None,
            label: "Cue".into(),
        });
    })
}

/// Sets a loop from seconds (for loops dragged on the waveform).
#[tauri::command]
pub fn set_loop(state: State<'_, AppState>, deck: u8, start: f64, end: f64, active: bool) -> R<()> {
    let id = deck_id(deck)?;
    let mut a = state.audio.lock();
    let sr = a.sample_rate as f64;
    a.send(Command::Deck(id, DeckCommand::SetLoop { start: start * sr, end: end * sr, active }));
    Ok(())
}

/// The waveform for drawing: `[u32 sample rate][u32 frames per column]` then 5 bytes per
/// column (peak, rms, low, mid, high), little endian.
#[tauri::command]
pub fn waveform(state: State<'_, AppState>, track_id: i64) -> R<tauri::ipc::Response> {
    let a = state.library.lock().analysis(track_id).map_err(err)?.ok_or("not analysed")?;
    let w = a.waveform.ok_or("no waveform")?;
    let mut out = Vec::with_capacity(8 + w.levels[0].columns.len() * 5);
    out.extend_from_slice(&w.sample_rate.to_le_bytes());
    out.extend_from_slice(&(w.levels[0].frames_per_column as u32).to_le_bytes());
    out.extend_from_slice(&w.base_bytes());
    Ok(tauri::ipc::Response::new(out))
}

// ------------------------------------------------------------------------- library

#[tauri::command]
pub fn library_search(state: State<'_, AppState>, query: String, limit: Option<usize>) -> R<Vec<TrackRow>> {
    let t = state.library.lock().search(&query, Some(limit.unwrap_or(5000))).map_err(err)?;
    Ok(t.iter().map(TrackRow::from).collect())
}

#[tauri::command]
pub fn library_stats(state: State<'_, AppState>) -> R<mixit_library::LibraryStats> {
    state.library.lock().stats().map_err(err)
}

#[tauri::command]
pub fn library_folders(state: State<'_, AppState>) -> R<Vec<String>> {
    Ok(state.library.lock().folders().map_err(err)?.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

#[tauri::command]
pub fn library_remove_folder(state: State<'_, AppState>, path: String) -> R<()> {
    state.library.lock().remove_folder(Path::new(&path)).map_err(err)
}

fn emit_job(app: &AppHandle, p: JobProgress) {
    let _ = app.emit("job", &p);
}

/// Runs a library job on its own thread and connection.
pub(crate) fn spawn_library_job(
    app: AppHandle,
    kind: &'static str,
    work: impl FnOnce(&AppHandle, &Library, &dyn Fn(usize, usize, String)) -> R<String> + Send + 'static,
) -> R<()> {
    let state = app.state::<AppState>();
    if state.job_running.swap(true, Ordering::SeqCst) {
        return Err("another library job is running".into());
    }
    state.job_cancel.store(false, Ordering::SeqCst);
    let lib = state.job_library()?;
    std::thread::Builder::new()
        .name(format!("mixit-job-{kind}"))
        .spawn(move || {
            let progress = |done: usize, total: usize, message: String| {
                emit_job(&app, JobProgress { kind, done, total, message, finished: false, error: None });
            };
            let r = work(&app, &lib, &progress);
            let (message, error) = match r {
                Ok(m) => (m, None),
                Err(e) => (String::new(), Some(e)),
            };
            emit_job(&app, JobProgress { kind, done: 0, total: 0, message, finished: true, error });
            let _ = app.emit("library-changed", ());
            app.state::<AppState>().job_running.store(false, Ordering::SeqCst);
        })
        .map_err(err)?;
    Ok(())
}

fn analyse_all(app: &AppHandle, lib: &Library, progress: &dyn Fn(usize, usize, String)) -> R<String> {
    let state = app.state::<AppState>();
    let opts = mixit_library::jobs::JobOptions { cache_dir: Some(state.paths.cache.clone()), ..Default::default() };
    let mut last_emit = std::time::Instant::now();
    let s = lib
        .analyze_pending(&opts, &state.job_cancel, |done, total, _| {
            progress(done, total, format!("Analysing {done} of {total}"));
            if last_emit.elapsed().as_secs_f32() > 2.0 {
                let _ = app.emit("library-changed", ());
                last_emit = std::time::Instant::now();
            }
        })
        .map_err(err)?;
    let heard =
        crate::listen::listen_all(app, lib, progress).unwrap_or_else(|e| format!("Couldn't listen to the tracks: {e}"));
    let beats = crate::beats::help_all(app, lib, progress)
        .unwrap_or_else(|e| format!("The beat helper couldn't check the tracks: {e}"));
    let also = |m: String| if m.is_empty() { m } else { format!(". {m}") };
    Ok(format!(
        "Analysed {} tracks{}{}{}",
        s.analysed,
        if s.failed > 0 { format!(", {} failed", s.failed) } else { String::new() },
        also(heard),
        also(beats)
    ))
}

/// Adds folders or files to the library, then analyses what is new.
#[tauri::command]
pub fn library_add(app: AppHandle, paths: Vec<String>) -> R<()> {
    spawn_library_job(app, "scan", move |app, lib, progress| {
        let mut added = 0;
        let mut errors = 0;
        for p in &paths {
            let p = PathBuf::from(p);
            if p.is_dir() {
                lib.add_folder(&p).map_err(err)?;
                let r = lib
                    .scan_folder(&p, |i, f| {
                        progress(i, 0, format!("Scanning {}", f.file_name().unwrap_or_default().to_string_lossy()))
                    })
                    .map_err(err)?;
                added += r.added.len() + r.moved.len();
                errors += r.errors.len();
            } else if mixit_io::is_audio_file(&p) {
                match lib.import_file(&p) {
                    Ok(_) => added += 1,
                    Err(_) => errors += 1,
                }
            }
        }
        let _ = app.emit("library-changed", ());
        let a = analyse_all(app, lib, progress)?;
        Ok(format!(
            "Added {added} tracks{}. {a}",
            if errors > 0 { format!(" ({errors} unreadable)") } else { String::new() }
        ))
    })
}

/// Adds one audio file to the library now and returns it (dropped on a deck, for
/// example). It is analysed when it is first loaded.
#[tauri::command]
pub fn library_import(app: AppHandle, state: State<'_, AppState>, path: String) -> R<TrackRow> {
    let p = PathBuf::from(&path);
    if !mixit_io::is_audio_file(&p) {
        return Err(format!(
            "{} is not a music file MixIt can read",
            p.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    let lib = state.library.lock();
    let id = match lib.import_file(&p).map_err(err)? {
        mixit_library::scan::Imported::Added(id)
        | mixit_library::scan::Imported::Updated(id)
        | mixit_library::scan::Imported::Moved(id)
        | mixit_library::scan::Imported::Unchanged(id) => id,
    };
    let t = lib.track(id).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(TrackRow::from(&t))
}

/// Generates the practice tracks the guide's labs use (once) and adds them to the
/// library, analysed.
#[tauri::command]
pub fn practice_add(app: AppHandle) -> R<()> {
    let dir = app.state::<AppState>().paths.practice.clone();
    spawn_library_job(app, "scan", move |app, lib, progress| {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let list = mixit_generator::practice::PRACTICE;
        let mut added = 0;
        for (i, p) in list.iter().enumerate() {
            if app.state::<AppState>().job_cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            progress(i, list.len(), format!("Making {}", p.title));
            let path = dir.join(format!("{}.wav", p.title));
            if !path.is_file() {
                let g = mixit_generator::generate(&p.spec(44_100));
                mixit_io::write_wav(&path, &g.audio, 2, g.sample_rate, mixit_io::WavDepth::Pcm16).map_err(err)?;
            }
            if lib.track_by_path(&path).map_err(err)?.is_none() {
                lib.import_file(&path).map_err(err)?;
                added += 1;
            }
        }
        let _ = app.emit("library-changed", ());
        let a = analyse_all(app, lib, progress)?;
        Ok(format!("Added {added} practice tracks. {a}"))
    })
}

#[tauri::command]
pub fn library_rescan(app: AppHandle) -> R<()> {
    spawn_library_job(app, "scan", |app, lib, progress| {
        let r = lib
            .rescan_all(|i, f| {
                progress(i, 0, format!("Checking {}", f.file_name().unwrap_or_default().to_string_lossy()))
            })
            .map_err(err)?;
        let a = analyse_all(app, lib, progress)?;
        Ok(format!("{} updated, {} moved, {} missing. {a}", r.updated.len(), r.moved.len(), r.missing.len()))
    })
}

#[tauri::command]
pub fn library_analyze(app: AppHandle) -> R<()> {
    spawn_library_job(app, "analyze", analyse_all)
}

#[tauri::command]
pub fn job_cancel(state: State<'_, AppState>) {
    state.job_cancel.store(true, Ordering::SeqCst);
    state.render_cancel.store(true, Ordering::SeqCst);
}

/// A track's cover art as the file holds it (JPEG or PNG bytes), or nothing.
#[tauri::command]
pub async fn track_artwork(state: State<'_, AppState>, id: i64) -> R<tauri::ipc::Response> {
    let path = state.library.lock().track(id).map_err(err)?.path;
    // Reading the tag can take a moment on a slow drive: not on the main thread.
    let bytes = tauri::async_runtime::spawn_blocking(move || {
        mixit_io::tags::read_artwork(&path).map(|(b, _)| b).unwrap_or_default()
    })
    .await
    .map_err(err)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub fn track_detail(state: State<'_, AppState>, id: i64) -> R<TrackDetail> {
    let lib = state.library.lock();
    let t = lib.track(id).map_err(err)?;
    let a = lib.analysis(id).map_err(err)?;
    let g = lib.grid(id).map_err(err)?;
    let c = lib.cues(id).map_err(err)?;
    Ok(TrackDetail::new(&t, a.as_ref(), g.as_ref(), &c))
}

#[tauri::command]
pub fn track_edit(app: AppHandle, state: State<'_, AppState>, id: i64, edit: TrackEdit) -> R<TrackRow> {
    let lib = state.library.lock();
    lib.edit_track(id, &edit).map_err(err)?;
    let row = TrackRow::from(&lib.track(id).map_err(err)?);
    let _ = app.emit("library-changed", ());
    Ok(row)
}

/// Applies the same edit to several tracks (only the fields given change).
#[tauri::command]
pub fn tracks_edit(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>, edit: TrackEdit) -> R<()> {
    {
        let lib = state.library.lock();
        for id in &ids {
            lib.edit_track(*id, &edit).map_err(err)?;
        }
    }
    let _ = app.emit("library-changed", ());
    Ok(())
}

#[derive(Serialize)]
pub struct WriteTagsResult {
    pub written: usize,
    /// (track id, why) for files that could not be written.
    pub failed: Vec<(i64, String)>,
}

/// Writes the library's details into the tracks' files. `notation` is how the key is
/// written: "camelot" (8A), "openKey" (1m) or "standard" (Am).
#[tauri::command]
pub async fn library_write_tags(app: AppHandle, ids: Vec<i64>, notation: String) -> R<WriteTagsResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let n = match notation.as_str() {
            "openKey" => mixit_core::key::KeyNotation::OpenKey,
            "standard" => mixit_core::key::KeyNotation::Standard,
            _ => mixit_core::key::KeyNotation::Camelot,
        };
        let mut out = WriteTagsResult { written: 0, failed: vec![] };
        for id in ids {
            // One track at a time, so the library stays usable while files are written.
            match state.library.lock().write_file_tags(id, n) {
                Ok(()) => out.written += 1,
                Err(e) => out.failed.push((id, e.to_string())),
            }
        }
        let _ = app.emit("library-changed", ());
        Ok(out)
    })
    .await
    .map_err(err)?
}

/// Writes the tracks' hot cues, loops and beat grids into their files the way Serato DJ
/// keeps them.
#[tauri::command]
pub async fn library_write_serato(app: AppHandle, ids: Vec<i64>) -> R<WriteTagsResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut out = WriteTagsResult { written: 0, failed: vec![] };
        for id in ids {
            match state.library.lock().write_serato_file(id) {
                Ok(()) => out.written += 1,
                Err(e) => out.failed.push((id, e.to_string())),
            }
        }
        let _ = app.emit("library-changed", ());
        Ok(out)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn tracks_remove(app: AppHandle, state: State<'_, AppState>, ids: Vec<i64>) -> R<()> {
    state.library.lock().remove_tracks(&ids).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

/// Tracks whose files cannot be found.
#[tauri::command]
pub fn library_missing(state: State<'_, AppState>) -> R<Vec<TrackRow>> {
    Ok(state.library.lock().missing_tracks().map_err(err)?.iter().map(TrackRow::from).collect())
}

/// Looks through a folder for missing tracks' files. Returns how many were found.
#[tauri::command]
pub async fn library_find_missing(app: AppHandle, folder: String) -> R<usize> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let found = state.library.lock().find_missing_in(Path::new(&folder)).map_err(err)?;
        let _ = app.emit("library-changed", ());
        Ok(found.len())
    })
    .await
    .map_err(err)?
}

/// Points one track at a file the user picked.
#[tauri::command]
pub fn library_relocate(app: AppHandle, state: State<'_, AppState>, id: i64, path: String) -> R<TrackRow> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(format!("{path} is not a file"));
    }
    let lib = state.library.lock();
    lib.relocate(id, &p).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(TrackRow::from(&lib.track(id).map_err(err)?))
}

/// Groups of tracks with the same audio.
#[tauri::command]
pub fn library_duplicates(state: State<'_, AppState>) -> R<Vec<Vec<TrackRow>>> {
    let lib = state.library.lock();
    let groups = lib.duplicates().map_err(err)?;
    Ok(groups
        .iter()
        .map(|g| g.iter().filter_map(|&id| lib.track(id).ok()).map(|t| TrackRow::from(&t)).collect())
        .collect())
}

/// Folds duplicates into the one to keep (playlists, tags, history and cues move over).
#[tauri::command]
pub fn library_merge(app: AppHandle, state: State<'_, AppState>, keep: i64, others: Vec<i64>) -> R<()> {
    state.library.lock().merge_tracks(keep, &others).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

// ------------------------------------------------------------------ backups

/// The library backups, newest first.
#[tauri::command]
pub fn library_backups(state: State<'_, AppState>) -> R<Vec<mixit_library::backup::BackupInfo>> {
    Ok(mixit_library::backup::list(&state.paths.backups))
}

/// Backs the library up now: into the backups folder, or to `path` when given (a copy
/// for another drive). Returns where it went.
#[tauri::command]
pub async fn library_backup(app: AppHandle, path: Option<String>) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        // A separate connection: the copy does not hold up the rest of the app.
        let lib = state.job_library()?;
        let out = match path {
            Some(p) => {
                let p = PathBuf::from(p);
                lib.backup_to(&p).map_err(err)?;
                p
            }
            None => lib.backup_into(&state.paths.backups, mixit_library::backup::BackupKind::Manual).map_err(err)?,
        };
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(err)?
}

/// Puts a backup back as the library. The library as it was is saved first (as a
/// "before restore" backup), so this can be undone. Returns that copy's path.
#[tauri::command]
pub async fn library_restore(app: AppHandle, path: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if state.job_running.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("A scan or analysis is running. Wait for it to finish (or stop it), then restore.".to_string());
        }
        let safety = state.library.lock().restore_from(Path::new(&path), &state.paths.backups).map_err(err)?;
        // Settings live in the library too.
        let settings = crate::state::Settings::load(&state.library.lock());
        *state.settings.lock() = settings;
        state.apply_mixer_settings();
        let _ = app.emit("library-changed", ());
        Ok(safety.to_string_lossy().into_owned())
    })
    .await
    .map_err(err)?
}

// ------------------------------------------------------------------ your own tags

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagDto {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub color: Option<u32>,
    /// Tracks that carry it.
    pub count: i64,
}

/// Every tag in the library with its number of tracks.
#[tauri::command]
pub fn tags_list(state: State<'_, AppState>) -> R<Vec<TagDto>> {
    let tags = state.library.lock().tag_counts().map_err(err)?;
    Ok(tags
        .into_iter()
        .map(|(t, count)| TagDto { id: t.id, name: t.name, category: t.category, color: t.color, count })
        .collect())
}

/// The tags of each of these tracks, as (track id, names); tracks without tags are left out.
#[tauri::command]
pub fn tags_of(state: State<'_, AppState>, ids: Vec<i64>) -> R<Vec<(i64, Vec<String>)>> {
    state.library.lock().tags_of(&ids).map_err(err)
}

/// Puts the tag `name` on the tracks (made in `category` if new), or takes it off.
#[tauri::command]
pub fn tags_set(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<i64>,
    name: String,
    category: String,
    on: bool,
) -> R<()> {
    state.library.lock().tag_by_name(&name, &category, &ids, on).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

/// Renames a tag (merging it into one that already has the name).
#[tauri::command]
pub fn tag_rename(app: AppHandle, state: State<'_, AppState>, id: i64, name: String) -> R<i64> {
    let kept = state.library.lock().rename_tag(id, &name).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(kept)
}

#[tauri::command]
pub fn tag_info(app: AppHandle, state: State<'_, AppState>, id: i64, category: String, color: Option<u32>) -> R<()> {
    state.library.lock().set_tag_info(id, &category, color).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

#[tauri::command]
pub fn tag_delete(app: AppHandle, state: State<'_, AppState>, id: i64) -> R<()> {
    state.library.lock().delete_tag(id).map_err(err)?;
    let _ = app.emit("library-changed", ());
    Ok(())
}

// ------------------------------------------------------------------ preview player

/// Puts a library track in the preview player and starts it at `seconds`. Returns the
/// track's length. A newer request made while this one decodes wins.
#[tauri::command]
pub async fn preview_load(app: AppHandle, track_id: i64, seconds: f64) -> R<f64> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let token = state.token();
        *state.preview.lock() = Some((token, track_id));
        let (path, grid) = {
            let lib = state.library.lock();
            (lib.track(track_id).map_err(err)?.path, lib.grid(track_id).ok().flatten())
        };
        if !path.is_file() {
            return Err(format!("file not found: {}", path.display()));
        }
        let sr = state.audio.lock().sample_rate;
        let grid = grid.filter(|g| g.bpm > 0.0).map(|g| Arc::new(g.resampled(sr)));
        let cache = mixit_io::DecodeCache::new(&state.paths.cache).ok();
        let loaded = mixit_io::load_track(&path, sr, cache.as_ref()).map_err(err)?;
        let audio = Arc::new(TrackAudio::new(sr, loaded.data));
        let len = audio.seconds();
        if state.preview.lock().is_none_or(|(t, _)| t != token) {
            return Ok(len);
        }
        let mut a = state.audio.lock();
        let start = seconds.clamp(0.0, len) * sr as f64;
        a.send(Command::Preview(PreviewCommand::Load(audio, start, grid)));
        a.send(Command::Preview(PreviewCommand::Play(true)));
        Ok(len)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn preview_play(state: State<'_, AppState>, on: bool) -> R<()> {
    state.audio.lock().send(Command::Preview(PreviewCommand::Play(on)));
    Ok(())
}

#[tauri::command]
pub fn preview_seek(state: State<'_, AppState>, seconds: f64) -> R<()> {
    let mut a = state.audio.lock();
    let sr = a.sample_rate as f64;
    a.send(Command::Preview(PreviewCommand::Seek(seconds.max(0.0) * sr)));
    Ok(())
}

/// Preview volume (0..2, linear) and where it is heard ("headphones" or "speakers").
#[tauri::command]
pub fn preview_settings(state: State<'_, AppState>, gain: f32, route: String) -> R<()> {
    let mut a = state.audio.lock();
    a.send(Command::Preview(PreviewCommand::SetGain(gain)));
    let r = if route == "speakers" { PreviewRoute::Speakers } else { PreviewRoute::Headphones };
    a.send(Command::Preview(PreviewCommand::SetRoute(r)));
    Ok(())
}

/// Plays the preview in time with the decks (tempo matched, bars lined up) or at its own speed.
#[tauri::command]
pub fn preview_sync(state: State<'_, AppState>, on: bool) -> R<()> {
    state.audio.lock().send(Command::Preview(PreviewCommand::SetSync(on)));
    Ok(())
}

#[tauri::command]
pub fn preview_close(state: State<'_, AppState>) -> R<()> {
    *state.preview.lock() = None;
    state.audio.lock().send(Command::Preview(PreviewCommand::Unload));
    Ok(())
}

fn energy_dir(s: &str) -> EnergyDirection {
    match s {
        "up" => EnergyDirection::Up,
        "down" => EnergyDirection::Down,
        _ => EnergyDirection::Steady,
    }
}

/// What to play after `trackId`. Tracks already played this session and tracks on decks
/// are left out.
#[tauri::command]
pub fn suggest_next(
    state: State<'_, AppState>,
    track_id: i64,
    energy: Option<String>,
    limit: Option<usize>,
    tolerance: Option<f64>,
) -> R<Vec<SuggestionRow>> {
    let mut exclude: Vec<i64> = state.decks.lock().iter().flatten().map(|d| d.track_id).collect();
    let session = *state.session.lock();
    let lib = state.library.lock();
    if let Some(s) = session {
        exclude.extend(lib.session_track_ids(s).map_err(err)?);
    }
    let opts = SuggestOptions {
        energy: energy_dir(energy.as_deref().unwrap_or("steady")),
        limit: limit.unwrap_or(30),
        tempo_tolerance_pct: tolerance.unwrap_or(6.0),
        exclude,
        ..Default::default()
    };
    let list = lib.suggest_next(track_id, &opts).map_err(err)?;
    Ok(list.iter().filter_map(|s| lib.track(s.id).ok().map(|t| SuggestionRow::new(s, &t))).collect())
}

/// A track that sounds like another, with how alike (0..1).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundMatch {
    pub track: TrackRow,
    pub score: f64,
}

/// Tracks that sound most like `track_id`: instruments, production and groove, whatever
/// the tempo or key. Empty until the track has been analysed.
#[tauri::command]
pub fn sounds_like(state: State<'_, AppState>, track_id: i64, limit: Option<usize>) -> R<Vec<SoundMatch>> {
    let lib = state.library.lock();
    let list = lib.sounds_like(track_id, limit.unwrap_or(50)).map_err(err)?;
    Ok(list
        .into_iter()
        .filter_map(|(id, score)| lib.track(id).ok().map(|t| SoundMatch { track: TrackRow::from(&t), score }))
        .collect())
}

/// Builds a set from the tracks `query` finds (within `playlist` if given): `minutes` long, its energy following
/// `shape` ("warmUp" | "build" | "peak" | "journey" | "coolDown" | "steady"), opening
/// with `seed` when given. `variety` other than 0 gives another set from the same tracks.
/// `vocals` is "any" (default), "breathe" (never three singers in a row) or "instrumental".
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn build_set(
    state: State<'_, AppState>,
    query: String,
    playlist: Option<i64>,
    minutes: f64,
    shape: String,
    seed: Option<i64>,
    variety: Option<u64>,
    vocals: Option<String>,
) -> R<Vec<TrackRow>> {
    let shape = mixit_library::setbuild::SetShape::parse(&shape).ok_or_else(|| format!("unknown set shape {shape}"))?;
    let vocals = vocals.as_deref().unwrap_or("any");
    let vocals =
        mixit_library::setbuild::VocalPlan::parse(vocals).ok_or_else(|| format!("unknown vocal plan {vocals}"))?;
    let opts = mixit_library::setbuild::BuildOptions {
        minutes,
        shape,
        seed,
        variety: variety.unwrap_or(0),
        vocals,
        ..Default::default()
    };
    let lib = state.library.lock();
    let ids = lib.build_set(&query, playlist, &opts).map_err(err)?;
    Ok(ids.into_iter().filter_map(|id| lib.track(id).ok().map(|t| TrackRow::from(&t))).collect())
}

// ------------------------------------------------------------------------- playlists

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDto {
    pub id: i64,
    pub parent: Option<i64>,
    pub name: String,
    /// "folder" | "list" | "smart"
    pub kind: &'static str,
    pub query: Option<String>,
    pub count: usize,
    pub duration: f64,
}

#[tauri::command]
pub fn playlists(state: State<'_, AppState>) -> R<Vec<PlaylistDto>> {
    let lib = state.library.lock();
    let all = lib.playlists().map_err(err)?;
    Ok(all
        .into_iter()
        .map(|p| {
            let ids = lib.playlist_tracks(p.id).unwrap_or_default();
            let duration = ids.iter().filter_map(|&id| lib.track(id).ok()).map(|t| t.duration).sum();
            PlaylistDto {
                id: p.id,
                parent: p.parent,
                name: p.name,
                kind: match p.kind {
                    PlaylistKind::Folder => "folder",
                    PlaylistKind::List => "list",
                    PlaylistKind::Smart => "smart",
                },
                query: p.query,
                count: ids.len(),
                duration,
            }
        })
        .collect())
}

#[tauri::command]
pub fn playlist_tracks(state: State<'_, AppState>, id: i64) -> R<Vec<TrackRow>> {
    let lib = state.library.lock();
    let ids = lib.playlist_tracks(id).map_err(err)?;
    Ok(ids.into_iter().filter_map(|i| lib.track(i).ok()).map(|t| TrackRow::from(&t)).collect())
}

#[tauri::command]
pub fn playlist_create(
    state: State<'_, AppState>,
    name: String,
    kind: String,
    parent: Option<i64>,
    query: Option<String>,
    tracks: Option<Vec<i64>>,
) -> R<i64> {
    let kind = match kind.as_str() {
        "folder" => PlaylistKind::Folder,
        "smart" => PlaylistKind::Smart,
        _ => PlaylistKind::List,
    };
    let lib = state.library.lock();
    let id = lib.create_playlist(&name, kind, parent, query.as_deref()).map_err(err)?;
    if let Some(t) = tracks.filter(|t| !t.is_empty()) {
        lib.add_to_playlist(id, &t).map_err(err)?;
    }
    Ok(id)
}

#[tauri::command]
pub fn playlist_rename(state: State<'_, AppState>, id: i64, name: String) -> R<()> {
    state.library.lock().rename_playlist(id, &name).map_err(err)
}

#[tauri::command]
pub fn playlist_set_query(state: State<'_, AppState>, id: i64, query: String) -> R<()> {
    state.library.lock().set_smart_query(id, &query).map_err(err)
}

#[tauri::command]
pub fn playlist_delete(state: State<'_, AppState>, id: i64) -> R<()> {
    state.library.lock().delete_playlist(id).map_err(err)
}

#[tauri::command]
pub fn playlist_add(state: State<'_, AppState>, id: i64, tracks: Vec<i64>) -> R<()> {
    state.library.lock().add_to_playlist(id, &tracks).map_err(err)
}

#[tauri::command]
pub fn playlist_remove(state: State<'_, AppState>, id: i64, indices: Vec<usize>) -> R<()> {
    state.library.lock().remove_from_playlist(id, &indices).map_err(err)
}

#[tauri::command]
pub fn playlist_reorder(state: State<'_, AppState>, id: i64, from: Vec<usize>, to: usize) -> R<()> {
    state.library.lock().reorder_playlist(id, &from, to).map_err(err)
}

/// Moves a playlist or folder into a folder (or to the top), at a position.
#[tauri::command]
pub fn playlist_move(state: State<'_, AppState>, id: i64, parent: Option<i64>, position: i64) -> R<()> {
    state.library.lock().move_playlist(id, parent, position).map_err(err)
}

/// Replaces a list's tracks (shuffle, remove duplicates, and the like).
#[tauri::command]
pub fn playlist_set_tracks(state: State<'_, AppState>, id: i64, tracks: Vec<i64>) -> R<()> {
    state.library.lock().set_playlist_tracks(id, &tracks).map_err(err)
}

/// Copies tracks' files into `dest/<name>/` with an M3U8 beside them, for a USB stick.
#[tauri::command]
pub fn tracks_copy_files(app: AppHandle, ids: Vec<i64>, dest: String, name: String, numbered: bool) -> R<()> {
    spawn_library_job(app, "copy", move |app, lib, progress| {
        let cancel = &app.state::<AppState>().job_cancel;
        let r = lib
            .copy_files(&ids, Path::new(&dest), &name, numbered, cancel, |done, total, title| {
                progress(done, total, if title.is_empty() { "Copying".into() } else { format!("Copying {title}") })
            })
            .map_err(err)?;
        let mut msg = format!("Copied {} of {} tracks to {}", r.copied + r.kept, ids.len(), r.folder.display());
        if !r.failed.is_empty() {
            msg.push_str(&format!(
                " ({} could not be copied: {})",
                r.failed.len(),
                r.failed.iter().take(2).map(|f| f.1.clone()).collect::<Vec<_>>().join("; ")
            ));
        }
        if r.cancelled {
            msg.push_str(", stopped before the end");
        }
        Ok(msg)
    })
}

/// Reorders a playlist into the smoothest tempo, key and energy path.
#[tauri::command]
pub fn playlist_order_set(state: State<'_, AppState>, id: i64, energy: Option<String>, start: Option<i64>) -> R<()> {
    let lib = state.library.lock();
    let ids = lib.playlist_tracks(id).map_err(err)?;
    let order = lib.order_set(&ids, start, energy_dir(energy.as_deref().unwrap_or("up"))).map_err(err)?;
    lib.set_playlist_tracks(id, &order).map_err(err)
}

#[tauri::command]
pub fn history(state: State<'_, AppState>) -> R<Vec<mixit_library::HistoryEntry>> {
    let Some(s) = *state.session.lock() else { return Ok(vec![]) };
    state.library.lock().session_history(s).map_err(err)
}

/// Past sets: the sessions that played something, newest first. The current one is marked.
#[tauri::command]
pub fn history_sessions(state: State<'_, AppState>) -> R<(Option<i64>, Vec<mixit_library::SessionInfo>)> {
    let current = *state.session.lock();
    Ok((current, state.library.lock().sessions().map_err(err)?))
}

/// What one session played, in order.
#[tauri::command]
pub fn history_of(state: State<'_, AppState>, session: i64) -> R<Vec<mixit_library::HistoryEntry>> {
    state.library.lock().session_history(session).map_err(err)
}

#[tauri::command]
pub fn history_rename(state: State<'_, AppState>, session: i64, name: String) -> R<()> {
    state.library.lock().rename_session(session, &name).map_err(err)
}

/// Forgets a past set's history (play counts stay).
#[tauri::command]
pub fn history_delete(app: AppHandle, state: State<'_, AppState>, session: i64) -> R<()> {
    state.library.lock().delete_session(session).map_err(err)?;
    let _ = app.emit("history-changed", ());
    Ok(())
}

#[tauri::command]
pub fn history_tracklist(state: State<'_, AppState>) -> R<String> {
    let Some(s) = *state.session.lock() else { return Ok(String::new()) };
    state.library.lock().session_tracklist(s).map_err(err)
}

// ------------------------------------------------------------------------- audio and settings

#[tauri::command]
pub fn audio_devices() -> Vec<mixit_host::DeviceInfo> {
    mixit_host::list_outputs()
}

#[tauri::command]
pub fn input_devices() -> Vec<mixit_host::DeviceInfo> {
    mixit_host::input::list_inputs()
}

/// What the mic channel is connected to, or why it is not.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicState {
    pub status: Option<crate::dto::MicStatus>,
    pub error: Option<String>,
    pub lost: bool,
}

#[tauri::command]
pub fn mic_status(state: State<'_, AppState>) -> MicState {
    let a = state.audio.lock();
    MicState { status: a.mic_status(), error: state.mic_error.lock().clone(), lost: a.mic_lost() }
}

/// Starts recording the mic channel (after its gain, low cut, gate and EQ).
#[tauri::command]
pub fn mic_record_start(state: State<'_, AppState>) -> R<String> {
    let mut rec = state.mic_recording.lock();
    if rec.is_some() {
        return Err("already recording the mic".into());
    }
    if state.audio.lock().mic_status().is_none() {
        return Err("turn the mic on first".into());
    }
    let dir = state.paths.recordings.join("Mic");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let name = format!("Mic {}.wav", crate::state::chrono_like_now().replace(':', "-"));
    let path = dir.join(name);
    let sr = state.audio.lock().sample_rate;
    let writer = mixit_host::recorder::StreamingWav::create(&path, sr, true).map_err(err)?;
    *rec = Some(crate::state::MicRecording { writer });
    state.audio.lock().send(Command::Mic(mixit_engine::MicCommand::Capture(true)));
    Ok(path.to_string_lossy().into_owned())
}

/// Stops the mic recording and returns the file. With `trim`, the silence before and
/// after is cut (for a pad sound).
#[tauri::command]
pub fn mic_record_stop(state: State<'_, AppState>, trim: bool) -> R<crate::dto::MicTake> {
    state.audio.lock().send(Command::Mic(mixit_engine::MicCommand::Capture(false)));
    std::thread::sleep(std::time::Duration::from_millis(60));
    let rec = state.mic_recording.lock().take().ok_or("not recording the mic")?;
    let mut w = rec.writer;
    let mut buf = Vec::new();
    state.audio.lock().ctl.drain_capture(&mut buf);
    w.write(&buf).map_err(err)?;
    let path = w.finish().map_err(err)?;
    let mut seconds = 0.0;
    if let Ok(d) = mixit_io::decode_file(&path) {
        seconds = d.frames() as f64 / d.sample_rate as f64;
        // Trim takes up to five minutes (pads); longer ones are kept as they are.
        if trim && seconds <= 300.0 {
            let t = mixit_dsp::util::trim_silence(&d.data, d.sample_rate, -48.0);
            if t.is_empty() {
                let _ = std::fs::remove_file(&path);
                return Err("the recording was silent: check the mic gain and meter".into());
            }
            seconds = t.len() as f64 / 2.0 / d.sample_rate as f64;
            mixit_io::write_wav(&path, &t, 2, d.sample_rate, mixit_io::WavDepth::Float32).map_err(err)?;
        }
    }
    Ok(crate::dto::MicTake { path: path.to_string_lossy().into_owned(), seconds })
}

#[tauri::command]
pub fn audio_status(state: State<'_, AppState>) -> AudioStatus {
    let a = state.audio.lock();
    let mut s = a.status.clone();
    s.buffer_frames = s.buffer_frames.or(Some(a.stats.snapshot().buffer_frames));
    s
}

/// Restarts the engine on new device settings and reloads the decks where they were.
fn restart_audio(app: &AppHandle) -> R<AudioStatus> {
    let state = app.state::<AppState>();
    let cfg = state.settings.lock().host_config();
    let tele = *state.audio.lock().ctl.telemetry();
    let reload: Vec<(u8, i64, f64)> = state
        .decks
        .lock()
        .iter()
        .enumerate()
        .filter_map(|(i, d)| d.as_ref().map(|d| (i as u8, d.track_id, tele.decks[i].position / d.sample_rate as f64)))
        .collect();
    {
        let mut a = state.audio.lock();
        a.stop();
        *a = Audio::start(&cfg);
    }
    state.apply_mixer_settings();
    state.apply_mic_settings();
    crate::sampler::load_all(&state);
    for (deck, track, pos) in reload {
        if let Ok(info) = load_track_blocking(&state, deck, track, Some(pos)) {
            let _ = app.emit("deck-loaded", &info);
        }
    }
    let s = state.audio.lock().status.clone();
    let _ = app.emit("audio-status", &s);
    Ok(s)
}

#[tauri::command]
pub fn settings_set(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> R<Settings> {
    let old = state.settings.lock().clone();
    settings.save(&state.library.lock())?;
    *state.settings.lock() = settings.clone();
    let audio_changed = old.device != settings.device
        || old.buffer_frames != settings.buffer_frames
        || old.sample_rate != settings.sample_rate
        || old.cue_channel != settings.cue_channel;
    let mic_changed = old.mic_enabled != settings.mic_enabled
        || old.mic_device != settings.mic_device
        || old.mic_channel != settings.mic_channel
        || old.mic_stereo != settings.mic_stereo
        || old.mic_voice != settings.mic_voice
        || old.mic_denoise != settings.mic_denoise;
    if audio_changed {
        restart_audio(&app)?;
    } else {
        state.apply_mixer_settings();
        if mic_changed {
            state.apply_mic_settings();
        }
    }
    Ok(settings)
}

/// Where saved layouts are kept in the library's settings. A newer layout format gets a key
/// of its own, so going back to an older MixIt never loses it.
const LAYOUTS_KEY: &str = "layouts.v1";
/// Far more than any real set of layouts; stops a runaway write from filling the library.
const LAYOUTS_MAX: usize = 1 << 20;

/// The saved layouts, as the UI wrote them (or nothing yet). Kept apart from the settings,
/// because saving those also sends the mixer's values to the engine.
#[tauri::command]
pub fn layouts_get(state: State<'_, AppState>) -> R<Option<String>> {
    state.library.lock().setting(LAYOUTS_KEY).map_err(err)
}

#[tauri::command]
pub fn layouts_set(state: State<'_, AppState>, text: String) -> R<()> {
    if text.len() > LAYOUTS_MAX {
        return Err("The layouts are too large to save.".into());
    }
    state.library.lock().set_setting(LAYOUTS_KEY, &text).map_err(err)
}

#[tauri::command]
pub fn record_start(state: State<'_, AppState>) -> R<String> {
    let mut rec = state.recording.lock();
    if rec.is_some() {
        return Err("already recording".into());
    }
    std::fs::create_dir_all(&state.paths.recordings).map_err(err)?;
    let name = format!("MixIt {}.wav", crate::state::chrono_like_now().replace(':', "-"));
    let path = state.paths.recordings.join(name);
    let (sr, float) = (state.audio.lock().sample_rate, state.settings.lock().record_float);
    let writer = mixit_host::recorder::StreamingWav::create(&path, sr, float).map_err(err)?;
    *rec = Some(Recording { writer, started: std::time::Instant::now() });
    state.audio.lock().send(Command::Global(mixit_engine::GlobalCommand::SetRecording(true)));
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn record_stop(state: State<'_, AppState>) -> R<String> {
    state.audio.lock().send(Command::Global(mixit_engine::GlobalCommand::SetRecording(false)));
    // Let the telemetry thread drain what is left.
    std::thread::sleep(std::time::Duration::from_millis(120));
    let rec = state.recording.lock().take().ok_or("not recording")?;
    let mut w = rec.writer;
    let mut buf = Vec::new();
    state.audio.lock().ctl.drain_recorder(&mut buf);
    w.write(&buf).map_err(err)?;
    let p = w.finish().map_err(err)?;
    Ok(p.to_string_lossy().into_owned())
}

/// The finished copy of a recording: "<name> (finished).wav" beside it.
fn finished_path(recording: &Path) -> PathBuf {
    let stem = recording.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Mix".into());
    recording.with_file_name(format!("{stem} (finished).wav"))
}

/// Finishes a recorded mix's tone and loudness ("Finish my mix"): like a track (`like`,
/// its file: usually one the mix played), or to club or streaming level (`target` "club" | "streaming"), and
/// writes the finished copy beside the recording, leaving the recording as it was.
/// Returns that copy's path; a "finish" job reports when it is done and what changed.
#[tauri::command]
pub fn finish_mix(app: AppHandle, path: String, target: String, like: Option<String>) -> R<String> {
    use mixit_analysis::finish::{CLUB_LUFS, FinishTarget, STREAMING_LUFS, finish, profile};
    let input = PathBuf::from(&path);
    let out = finished_path(&input);
    let reference = like.map(PathBuf::from);
    let level = match target.as_str() {
        "club" => CLUB_LUFS,
        "streaming" => STREAMING_LUFS,
        _ if reference.is_some() => STREAMING_LUFS,
        t => return Err(format!("finish like a track, or to club or streaming level, not {t}")),
    };
    let result = out.clone();
    std::thread::Builder::new()
        .name("mixit-finish".into())
        .spawn(move || {
            let step = |done: usize, message: &str| {
                emit_job(
                    &app,
                    JobProgress {
                        kind: "finish",
                        done,
                        total: 3,
                        message: message.into(),
                        finished: false,
                        error: None,
                    },
                )
            };
            let done = (|| -> Result<String, String> {
                step(0, "Reading the recording");
                let mix = mixit_io::decode_file(&input).map_err(|e| format!("{}: {e}", input.display()))?;
                let target = match &reference {
                    Some(r) => {
                        step(1, "Listening to the track to match");
                        let d = mixit_io::decode_file(r).map_err(|e| format!("{}: {e}", r.display()))?;
                        FinishTarget::Like(profile(&d.data, d.sample_rate))
                    }
                    None => FinishTarget::Loudness(level),
                };
                step(2, "Finishing the tone and loudness");
                let (audio, finished) = finish(&mix.data, mix.sample_rate, &target);
                mixit_io::write_wav(&out, &audio, 2, mix.sample_rate, mixit_io::WavDepth::Float32).map_err(err)?;
                Ok(finished.notes.join(". "))
            })();
            let (message, error) = match done {
                Ok(m) => (m, None),
                Err(e) => (String::new(), Some(e)),
            };
            emit_job(&app, JobProgress { kind: "finish", done: 3, total: 3, message, finished: true, error });
        })
        .map_err(err)?;
    Ok(result.to_string_lossy().into_owned())
}

/// Writes a tracklist, CUE sheet or exported layout (only `.cue`, `.txt`, `.m3u8` and `.mixitlayout` files).
#[tauri::command]
pub fn save_text(path: String, text: String) -> R<()> {
    let p = PathBuf::from(&path);
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !["cue", "txt", "m3u8", "mixitlayout"].contains(&ext.as_str()) {
        return Err(format!("not a text file MixIt writes: {path}"));
    }
    std::fs::write(&p, text).map_err(|e| format!("{path}: {e}"))
}

// ------------------------------------------------------------------------- mix projects

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomixRequest {
    pub transition: String,
    /// "first" | "follow" | a BPM
    pub tempo: String,
    pub overlap: f64,
    pub harmonic: bool,
    pub reorder: bool,
    pub energy: String,
    pub name: String,
}

impl Default for AutomixRequest {
    fn default() -> Self {
        AutomixRequest {
            transition: "bassSwap".into(),
            tempo: "first".into(),
            overlap: 32.0,
            harmonic: true,
            reorder: false,
            energy: "up".into(),
            name: "Automix".into(),
        }
    }
}

#[tauri::command]
pub fn automix(state: State<'_, AppState>, tracks: Vec<i64>, options: AutomixRequest) -> R<MixProject> {
    if tracks.len() < 2 {
        return Err("pick at least two tracks".into());
    }
    let lib = state.library.lock();
    let ids =
        if options.reorder { lib.order_set(&tracks, None, energy_dir(&options.energy)).map_err(err)? } else { tracks };
    let plans = lib.plan_tracks(&ids).map_err(err)?;
    let transition = TransitionKind::ALL
        .into_iter()
        .find(|t| transition_id(*t) == options.transition)
        .unwrap_or(TransitionKind::BassSwap);
    let tempo = match options.tempo.as_str() {
        "first" => TempoPolicy::FirstTrack,
        "follow" => TempoPolicy::Follow,
        s => TempoPolicy::Fixed(s.parse().map_err(|_| "tempo must be first, follow or a BPM")?),
    };
    let o = AutomixOptions {
        transition,
        max_overlap: options.overlap.max(4.0),
        min_overlap: (options.overlap / 2.0).clamp(4.0, 16.0),
        tempo,
        harmonic: options.harmonic,
        ..Default::default()
    };
    mixit_project::automix::automix(&options.name, &plans, &o).map_err(|e| format!("{e:?}"))
}

fn project_from_value(v: serde_json::Value) -> R<MixProject> {
    MixProject::from_json(&v.to_string()).map_err(err)
}

#[tauri::command]
pub fn project_save(path: String, project: serde_json::Value) -> R<()> {
    let p = project_from_value(project)?;
    std::fs::write(&path, p.to_json()).map_err(err)
}

#[tauri::command]
pub fn project_open(path: String) -> R<MixProject> {
    let s = std::fs::read_to_string(&path).map_err(err)?;
    MixProject::from_json(&s).map_err(err)
}

#[tauri::command]
pub fn project_check(project: serde_json::Value) -> R<Vec<String>> {
    let p = project_from_value(project)?;
    Ok(p.check().iter().map(|i| format!("{i:?}")).collect())
}

/// Renders a project to samples, reporting progress as "render" jobs. Runs on the
/// calling thread.
fn render_samples(app: &AppHandle, p: &MixProject, label: &str) -> R<(Vec<f32>, u32)> {
    app.state::<AppState>().render_cancel.store(false, Ordering::SeqCst);
    render_with(app, p, label, &mixit_host::project::RenderOptions::default())
}

fn render_with(
    app: &AppHandle,
    p: &MixProject,
    label: &str,
    opts: &mixit_host::project::RenderOptions,
) -> R<(Vec<f32>, u32)> {
    let state = app.state::<AppState>();
    let lib = state.job_library()?;
    let mut r = mixit_cli::resolve::Resolver::new(
        opts.sample_rate,
        Some(&lib),
        mixit_io::DecodeCache::new(state.paths.cache.clone()).ok(),
    );
    let mut last = 0.0f32;
    let cancel = state.render_cancel.clone();
    let res = mixit_host::project::render_project(
        p,
        opts,
        |c| r.resolve(c),
        &cancel,
        |f| {
            if f - last > 0.01 {
                last = f;
                emit_job(
                    app,
                    JobProgress {
                        kind: "render",
                        done: (f * 1000.0) as usize,
                        total: 1000,
                        message: format!("{label} {:.0} %", f * 100.0),
                        finished: false,
                        error: None,
                    },
                );
            }
        },
    );
    res.map(|a| (a, opts.sample_rate)).map_err(|e| r.last_error.clone().unwrap_or_else(|| e.to_string()))
}

/// Bounces a project to `path` in the background ("job" events with kind "render").
#[tauri::command]
/// With `target_lufs` the finished mix is turned up or down to that loudness (never past
/// −1 dB peak).
pub fn project_render(
    app: AppHandle,
    project: serde_json::Value,
    path: String,
    format: Option<String>,
    target_lufs: Option<f64>,
) -> R<()> {
    let p = project_from_value(project)?;
    let out = PathBuf::from(&path);
    let fmt = mixit_cli::ops::format_for(&out, format.as_deref()).map_err(err)?;
    std::thread::Builder::new()
        .name("mixit-render".into())
        .spawn(move || {
            let done = render_samples(&app, &p, "Rendering").and_then(|(mut audio, sr)| {
                let note = match target_lufs {
                    Some(t) => {
                        let fix = mixit_engine::arrangement::normalize_loudness(&mut audio, sr, t, -1.0);
                        if fix.peak_limited {
                            format!(
                                " (at {:.1} LUFS: louder would clip; turn up the glue or limiter to get closer to {t})",
                                fix.measured_lufs + fix.gain_db
                            )
                        } else {
                            format!(" (at {t} LUFS)")
                        }
                    }
                    None => String::new(),
                };
                mixit_cli::ops::write_audio(&out, &audio, sr, fmt)
                    .map(|_| format!("Saved {}{note}", out.display()))
                    .map_err(|e| e.to_string())
            });
            let (message, error) = match done {
                Ok(m) => (m, None),
                Err(e) => (String::new(), Some(e)),
            };
            emit_job(&app, JobProgress { kind: "render", done: 1000, total: 1000, message, finished: true, error });
        })
        .map_err(err)?;
    Ok(())
}

/// Bounces each lane of a project to its own file in `folder` ("<name> - Deck A.flac"),
/// all the same length so they line up in another program. Stems skip the master strip
/// and limiter, so added together they make the mix.
#[tauri::command]
pub fn project_render_stems(
    app: AppHandle,
    project: serde_json::Value,
    folder: String,
    format: Option<String>,
) -> R<()> {
    let p = project_from_value(project)?;
    let lanes = p.used_lanes();
    if lanes.is_empty() {
        return Err("the project has no clips".into());
    }
    let ext = if format.as_deref() == Some("wav") { "wav" } else { "flac" };
    let dir = PathBuf::from(&folder);
    std::thread::Builder::new()
        .name("mixit-stems".into())
        .spawn(move || {
            let state = app.state::<AppState>();
            state.render_cancel.store(false, Ordering::SeqCst);
            let base = mixit_host::project::RenderOptions::default();
            let opts = mixit_host::project::RenderOptions {
                limiter: false,
                length_seconds: Some(p.length_seconds() + base.tail),
                ..base
            };
            let safe = mixit_library::m3u::safe_file_name(&p.name);
            let mut written = Vec::new();
            let mut error = None;
            for lane in &lanes {
                let mut stem = p.lane_only(*lane);
                stem.master_strip = None;
                let letter = (b'A' + lane) as char;
                let out = dir.join(format!("{} - Deck {letter}.{ext}", safe.trim()));
                let fmt = match mixit_cli::ops::format_for(&out, None) {
                    Ok(f) => f,
                    Err(e) => {
                        error = Some(e.to_string());
                        break;
                    }
                };
                match render_with(&app, &stem, &format!("Stem {letter}"), &opts).and_then(|(audio, sr)| {
                    mixit_cli::ops::write_audio(&out, &audio, sr, fmt).map_err(|e| e.to_string())
                }) {
                    Ok(()) => written.push(out),
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            }
            let message = format!(
                "Saved {} stem{} in {}",
                written.len(),
                if written.len() == 1 { "" } else { "s" },
                dir.display()
            );
            emit_job(&app, JobProgress { kind: "render", done: 1000, total: 1000, message, finished: true, error });
        })
        .map_err(err)?;
    Ok(())
}

/// Renders the beats [from_beat, to_beat) of a project and returns it as a 16-bit WAV,
/// so the arrange view can play a passage without bouncing the whole mix.
#[tauri::command]
pub async fn project_preview(
    app: AppHandle,
    project: serde_json::Value,
    from_beat: f64,
    to_beat: f64,
) -> R<tauri::ipc::Response> {
    let p = project_from_value(project)?.excerpt(from_beat, to_beat);
    tauri::async_runtime::spawn_blocking(move || {
        let res = render_samples(&app, &p, "Preparing preview");
        let finish = |error: Option<String>| {
            emit_job(
                &app,
                JobProgress { kind: "render", done: 1000, total: 1000, message: String::new(), finished: true, error },
            )
        };
        let (audio, sr) = match res {
            Ok(x) => x,
            Err(e) => {
                finish(Some(e.clone()));
                return Err(e);
            }
        };
        let dir = app.state::<AppState>().paths.cache.clone();
        std::fs::create_dir_all(&dir).map_err(err)?;
        let path = dir.join("preview.wav");
        mixit_cli::ops::write_audio(&path, &audio, sr, mixit_cli::ops::parse_format("wav16").map_err(err)?)
            .map_err(err)?;
        let bytes = std::fs::read(&path).map_err(err)?;
        finish(None);
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(err)?
}

/// Renders beats `from_beat..to_beat` of a project and plays them in the preview player
/// (heard where previews go, the headphones when there is a headphone output), so a mix
/// can be heard before it happens without the audience hearing it. Returns its seconds.
#[tauri::command]
pub async fn project_preview_play(app: AppHandle, project: serde_json::Value, from_beat: f64, to_beat: f64) -> R<f64> {
    let p = project_from_value(project)?.excerpt(from_beat, to_beat);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let token = state.token();
        // No library track: a rendered passage (the id is never a track's).
        *state.preview.lock() = Some((token, -1));
        let sr = state.audio.lock().sample_rate;
        state.render_cancel.store(false, Ordering::SeqCst);
        let opts = mixit_host::project::RenderOptions { sample_rate: sr, tail: 0.5, ..Default::default() };
        let res = render_with(&app, &p, "Preparing the mix", &opts);
        emit_job(
            &app,
            JobProgress {
                kind: "render",
                done: 1000,
                total: 1000,
                message: String::new(),
                finished: true,
                error: res.as_ref().err().cloned(),
            },
        );
        let (data, sr) = res?;
        let audio = Arc::new(TrackAudio::new(sr, data));
        let len = audio.seconds();
        if state.preview.lock().is_none_or(|(t, _)| t != token) {
            return Ok(len);
        }
        let mut a = state.audio.lock();
        a.send(Command::Preview(PreviewCommand::Load(audio, 0.0, None)));
        a.send(Command::Preview(PreviewCommand::Play(true)));
        Ok(len)
    })
    .await
    .map_err(err)?
}

// ------------------------------------------------------------------------- exchange

#[tauri::command]
pub fn import_rekordbox(app: AppHandle, path: String) -> R<()> {
    spawn_library_job(app, "import", move |app, lib, progress| {
        progress(0, 0, "Reading Rekordbox collection".into());
        let r = lib.import_rekordbox_xml(Path::new(&path)).map_err(err)?;
        let a = analyse_all(app, lib, progress)?;
        Ok(format!(
            "Imported {} tracks, {} playlists, {} cues ({} files not found). {a}",
            r.tracks,
            r.playlists,
            r.cues,
            r.missing.len()
        ))
    })
}

#[tauri::command]
pub fn import_serato(app: AppHandle, path: String) -> R<()> {
    spawn_library_job(app, "import", move |app, lib, progress| {
        progress(0, 0, "Reading Serato library".into());
        let r = lib.import_serato(Path::new(&path)).map_err(err)?;
        let a = analyse_all(app, lib, progress)?;
        Ok(format!(
            "Imported {} tracks, {} crates, {} cues, {} beat grids ({} files not found). {a}",
            r.tracks,
            r.playlists,
            r.cues,
            r.grids,
            r.missing.len()
        ))
    })
}

#[tauri::command]
pub fn import_virtualdj(app: AppHandle, path: String) -> R<()> {
    spawn_library_job(app, "import", move |app, lib, progress| {
        progress(0, 0, "Reading VirtualDJ library".into());
        let r = lib.import_virtualdj(Path::new(&path)).map_err(err)?;
        let a = analyse_all(app, lib, progress)?;
        Ok(format!(
            "Imported {} tracks, {} playlists, {} cues, {} beat grids ({} files not found). {a}",
            r.tracks,
            r.playlists,
            r.cues,
            r.grids,
            r.missing.len()
        ))
    })
}

#[tauri::command]
pub fn import_traktor(app: AppHandle, path: String) -> R<()> {
    spawn_library_job(app, "import", move |app, lib, progress| {
        progress(0, 0, "Reading Traktor collection".into());
        let r = lib.import_traktor_nml(Path::new(&path)).map_err(err)?;
        let a = analyse_all(app, lib, progress)?;
        Ok(format!(
            "Imported {} tracks, {} playlists, {} cues, {} beat grids ({} files not found). {a}",
            r.tracks,
            r.playlists,
            r.cues,
            r.grids,
            r.missing.len()
        ))
    })
}

#[tauri::command]
pub fn export_rekordbox(state: State<'_, AppState>, path: String, playlist: Option<i64>) -> R<()> {
    let lib = state.library.lock();
    let ids = match playlist {
        Some(p) => Some(lib.playlist_tracks(p).map_err(err)?),
        None => None,
    };
    lib.export_rekordbox_xml(ids.as_deref(), Path::new(&path)).map_err(err)
}

#[tauri::command]
pub fn export_traktor(state: State<'_, AppState>, path: String, playlist: Option<i64>) -> R<()> {
    let lib = state.library.lock();
    let ids = match playlist {
        Some(p) => Some(lib.playlist_tracks(p).map_err(err)?),
        None => None,
    };
    lib.export_traktor_nml(ids.as_deref(), Path::new(&path)).map_err(err)
}

#[tauri::command]
pub fn export_playlist(state: State<'_, AppState>, playlist: i64, path: String) -> R<()> {
    let lib = state.library.lock();
    let ids = lib.playlist_tracks(playlist).map_err(err)?;
    let p = Path::new(&path);
    if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        lib.export_csv(&ids, p).map_err(err)
    } else {
        lib.export_m3u(&ids, p, false).map_err(err)
    }
}

#[tauri::command]
pub fn import_m3u(state: State<'_, AppState>, path: String) -> R<i64> {
    let lib = state.library.lock();
    let (ids, _missing) = lib.import_m3u(Path::new(&path)).map_err(err)?;
    let name = Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let id = lib.create_playlist(&name, PlaylistKind::List, None, None).map_err(err)?;
    lib.add_to_playlist(id, &ids).map_err(err)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_ids_are_camel_case() {
        assert_eq!(transition_id(TransitionKind::BassSwap), "bassSwap");
        assert_eq!(transition_id(TransitionKind::Cut), "cut");
    }

    #[test]
    fn the_finished_copy_sits_beside_the_recording() {
        let p = finished_path(Path::new("/music/Recordings/MixIt 2026-11-26 21-04.wav"));
        assert_eq!(p, Path::new("/music/Recordings/MixIt 2026-11-26 21-04 (finished).wav"));
    }
}

// --------------------------------------------------------------------- sampler

#[tauri::command]
pub async fn sampler_load(app: AppHandle, pad: usize, source: PadSource) -> R<PadInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let info = crate::sampler::load(&state, pad, source, false)?;
        crate::sampler::save(&state);
        Ok(info)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn sampler_clear(state: State<'_, AppState>, pad: usize) -> R<PadInfo> {
    let info = crate::sampler::clear(&state, pad)?;
    crate::sampler::save(&state);
    Ok(info)
}

#[tauri::command]
pub fn sampler_set(state: State<'_, AppState>, pad: usize, patch: PadPatch) -> R<PadInfo> {
    let info = crate::sampler::patch(&state, pad, patch)?;
    crate::sampler::save(&state);
    Ok(info)
}

/// Puts the built-in kit back on every pad.
#[tauri::command]
pub async fn sampler_reset(app: AppHandle) -> R<Vec<PadInfo>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        for p in crate::sampler::default_pads() {
            crate::sampler::load(&state, p.pad, p.source, false)?;
        }
        crate::sampler::save(&state);
        Ok(state.pads.lock().clone())
    })
    .await
    .map_err(err)?
}

/// Puts the step sequencer's patterns and settings on the engine.
#[tauri::command]
pub fn sampler_sequence(state: State<'_, AppState>, sequencer: mixit_engine::view::SequencerDto) {
    let mut a = state.audio.lock();
    for c in mixit_engine::view::sequencer_commands(&sequencer, crate::sampler::PADS) {
        a.send(Command::Sampler(c));
    }
}

#[tauri::command]
pub fn sampler_stop_all(state: State<'_, AppState>) {
    state.audio.lock().send(Command::Sampler(mixit_engine::SamplerCommand::StopAll));
}

// ---------------------------------------------------------------------------------- stems

fn stem_dir(state: &AppState) -> PathBuf {
    state.paths.cache.join("stems")
}

fn stem_audio([vocals, drums, bass]: [Vec<f32>; 3]) -> mixit_engine::StemAudio {
    mixit_engine::StemAudio { vocals, drums, bass }
}

enum TrainedSplit {
    #[cfg_attr(not(feature = "stems-model"), allow(dead_code))]
    Stopped,
    /// The model couldn't be fetched or run, or this build has none; the reason in
    /// plain words.
    Unavailable(String),
}

/// Splits with the trained model, downloading it first if it isn't there yet.
#[cfg(feature = "stems-model")]
fn trained_split(
    state: &AppState,
    sr: u32,
    audio: &[f32],
    title: &str,
    progress: &dyn Fn(f32, String),
    running: &dyn Fn() -> bool,
) -> Result<([Vec<f32>; 3], &'static str), TrainedSplit> {
    use mixit_ml::MlError;
    use mixit_ml::models::{HTDEMUCS, ModelStore};
    let why = |e: MlError| match e {
        MlError::Cancelled => TrainedSplit::Stopped,
        e => TrainedSplit::Unavailable(e.to_string()),
    };
    let store = ModelStore::new(&state.paths.models);
    let splitting = format!("Splitting {title} into stems");
    let (cleaner, best) = {
        let s = state.settings.lock();
        (s.clean_vocals, s.stem_model == "bs-roformer-sw")
    };
    // The best-quality splitter, when asked for. Its vocals score above the vocal
    // splitter's, so cleaner vocals adds nothing to it. If it can't be had or run, the
    // standard splitter below takes over.
    if best {
        use mixit_ml::models::BS_ROFORMER_SW;
        let mb = BS_ROFORMER_SW.bytes / 1_000_000;
        let slow = format!("Splitting {title} into stems with the best-quality splitter (slow)");
        let found = store
            .fetch(&BS_ROFORMER_SW, |p| {
                progress(0.25 * p, format!("Getting the best-quality stem splitter ({mb} MB, only the first time)"));
                running()
            })
            .and_then(|path| mixit_ml::bs_roformer::BsRoformerSw::load(&path))
            .and_then(|mut model| {
                progress(0.25, slow.clone());
                mixit_ml::bs_roformer::split(&mut model, sr, audio, |p| {
                    progress(0.25 + 0.75 * p, slow.clone());
                    running()
                })
            });
        match found {
            Ok(s) => return Ok(([s.vocals, s.drums, s.bass], "bs-roformer-sw")),
            Err(MlError::Cancelled) => return Err(TrainedSplit::Stopped),
            Err(_) => {}
        }
    }
    let mb = HTDEMUCS.bytes / 1_000_000;
    let path = store
        .fetch(&HTDEMUCS, |p| {
            progress(0.25 * p, format!("Getting the stem splitter ({mb} MB, only the first time)"));
            running()
        })
        .map_err(why)?;
    // With cleaner vocals the stem splitter takes the first half of the bar, the vocal
    // splitter the rest.
    let share = if cleaner { 0.35 } else { 0.75 };
    progress(0.25, splitting.clone());
    let mut model = mixit_ml::stems::HtDemucs::load(&path).map_err(why)?;
    let s = mixit_ml::stems::split(&mut model, sr, audio, |p| {
        progress(0.25 + share * p, splitting.clone());
        running()
    })
    .map_err(why)?;
    drop(model);
    if !cleaner {
        return Ok(([s.vocals, s.drums, s.bass], "htdemucs"));
    }
    // Cleaner vocals; if the vocal splitter can't be had or run, the stem splitter's
    // vocals stay.
    use mixit_ml::models::MEL_ROFORMER;
    let mb = MEL_ROFORMER.bytes / 1_000_000;
    let cleaning = format!("Taking the vocals out of {title} cleanly (the slow part)");
    let clean = store
        .fetch(&MEL_ROFORMER, |p| {
            progress(0.6, format!("Getting the vocal splitter ({mb} MB, only the first time): {:.0} %", p * 100.0));
            running()
        })
        .and_then(|vpath| mixit_ml::vocal_split::MelRoformer::load(&vpath))
        .and_then(|mut model| {
            progress(0.6, cleaning.clone());
            mixit_ml::vocal_split::vocals(&mut model, sr, audio, |p| {
                progress(0.6 + 0.4 * p, cleaning.clone());
                running()
            })
        });
    match clean {
        Ok(v) => Ok(([v, s.drums, s.bass], "htdemucs+mel-roformer")),
        Err(mixit_ml::MlError::Cancelled) => Err(TrainedSplit::Stopped),
        Err(_) => Ok(([s.vocals, s.drums, s.bass], "htdemucs")),
    }
}

#[cfg(not(feature = "stems-model"))]
fn trained_split(
    _state: &AppState,
    _sr: u32,
    _audio: &[f32],
    _title: &str,
    _progress: &dyn Fn(f32, String),
    _running: &dyn Fn() -> bool,
) -> Result<([Vec<f32>; 3], &'static str), TrainedSplit> {
    Err(TrainedSplit::Unavailable("this build has no trained splitter".into()))
}

/// Splits a track into stems in the background (vocals, drums, bass, and the rest as
/// melody), keeps them for next time, and gives them to any deck playing the track.
#[tauri::command]
pub fn stems_split(app: AppHandle, state: State<'_, AppState>, track_id: i64) -> R<()> {
    if state.stems_running.swap(true, Ordering::SeqCst) {
        return Err("Already splitting a track. Wait for it to finish.".into());
    }
    state.stems_cancel.store(false, Ordering::SeqCst);
    let track = match state.library.lock().track(track_id) {
        Ok(t) => t,
        Err(e) => {
            state.stems_running.store(false, Ordering::SeqCst);
            return Err(err(e));
        }
    };
    let spawned = std::thread::Builder::new().name("mixit-stems".into()).spawn(move || {
        let state = app.state::<AppState>();
        let title = if track.title.is_empty() { "the track".to_string() } else { format!("“{}”", track.title) };
        let progress = |p: f32, message: String| {
            emit_job(
                &app,
                JobProgress {
                    kind: "stems",
                    done: (p * 1000.0) as usize,
                    total: 1000,
                    message,
                    finished: false,
                    error: None,
                },
            );
        };
        let r = (|| -> R<String> {
            let splitting = format!("Splitting {title} into stems");
            progress(0.0, splitting.clone());
            let sr = state.audio.lock().sample_rate;
            let cache = mixit_io::DecodeCache::new(&state.paths.cache).ok();
            let loaded = mixit_io::load_track(&track.path, sr, cache.as_ref()).map_err(err)?;
            let running = || !state.stems_cancel.load(Ordering::SeqCst);
            let mut note = String::new();
            let trained = if state.settings.lock().trained_stems {
                match trained_split(&state, sr, &loaded.data, &title, &progress, &running) {
                    Ok(parts) => Some(parts),
                    Err(TrainedSplit::Stopped) => return Err("Stopped splitting".into()),
                    Err(TrainedSplit::Unavailable(why)) => {
                        note = format!(" (The trained splitter wasn't available: {why}. This used the quick split.)");
                        None
                    }
                }
            } else {
                None
            };
            let (parts, method) = match trained {
                Some(found) => found,
                None => {
                    let split = mixit_analysis::stems::quick_split(sr, &loaded.data, |p| {
                        progress(0.05 + 0.9 * p, splitting.clone());
                        running()
                    })
                    .ok_or("Stopped splitting")?;
                    ([split.vocals, split.drums, split.bass], "quick")
                }
            };
            mixit_io::StemCache::new(stem_dir(&state))
                .map_err(err)?
                .put(&loaded.hash, sr, method, [&parts[0], &parts[1], &parts[2]])
                .map_err(err)?;
            // Decks playing this track get the stems straight away.
            let decks: Vec<usize> = state
                .decks
                .lock()
                .iter()
                .enumerate()
                .filter(|(_, d)| d.as_ref().is_some_and(|d| d.track_id == track_id && d.sample_rate == sr))
                .map(|(i, _)| i)
                .collect();
            for i in decks {
                let st = Arc::new(stem_audio(parts.clone()));
                state.audio.lock().send(Command::Deck(DeckId(i as u8), DeckCommand::SetStems(st)));
            }
            Ok(format!("{title} is split: turn its vocals, drums, bass and melody up and down on the deck.{note}"))
        })();
        let (message, error) = match r {
            Ok(m) => (m, None),
            Err(e) => (String::new(), Some(e)),
        };
        emit_job(&app, JobProgress { kind: "stems", done: 1000, total: 1000, message, finished: true, error });
        state.stems_running.store(false, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        state.stems_running.store(false, Ordering::SeqCst);
        return Err(err(e));
    }
    Ok(())
}

/// Stops a split in progress (nothing is kept).
#[tauri::command]
pub fn stems_cancel(state: State<'_, AppState>) {
    state.stems_cancel.store(true, Ordering::SeqCst);
}
