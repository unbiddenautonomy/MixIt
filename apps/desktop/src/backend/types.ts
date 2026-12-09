// Mirrors apps/desktop/src-tauri/src/dto.rs and the library/engine types it exposes.

export interface KeyDto {
  /** 0..23: C major = 0 … B major = 11, C minor = 12 … B minor = 23. */
  index: number;
  camelot: string;
  openKey: string;
  name: string;
}

export interface TrackRow {
  id: number;
  path: string;
  title: string;
  artist: string;
  album: string;
  genre: string;
  label: string;
  year: number | null;
  duration: number;
  bpm: number | null;
  key: KeyDto | null;
  energy: number | null;
  /** Percent of the track with singing or rapping (from analysis). */
  vocals?: number | null;
  lufs: number | null;
  rating: number;
  color: number | null;
  playCount: number;
  lastPlayed: number | null;
  addedAt: number;
  missing: boolean;
  analysis: "pending" | "done" | "failed";
  comment: string;
  /** The file has cover art (`Backend.artwork` reads it). */
  hasArt?: boolean;
}

/** One of your own tags ("vocal", "peak time"), with how many tracks carry it. */
export interface TagDto {
  id: number;
  name: string;
  /** A group for the tag ("Vibe", "Vocals"), empty for none. */
  category: string;
  color: number | null;
  count: number;
}

/** A copy of the library (tracks, analysis, cues, playlists, tags, history; not the music files). */
export interface BackupInfo {
  path: string;
  /** Made by hand, by the daily backup, or saved just before a restore. */
  kind: "manual" | "auto" | "beforeRestore";
  /** Unix seconds. */
  created: number;
  bytes: number;
  /** Tracks in it (null when the file could not be read). */
  tracks: number | null;
}

export interface SectionDto {
  start: number;
  end: number;
  bars: number;
  label: string;
  energy: number;
}

export type CueRole = "load" | "mixIn" | "mixOut" | "section" | "hot" | "memory" | "main";

export interface CueDto {
  role: CueRole;
  slot: number | null;
  seconds: number;
  loopSeconds: number | null;
  label: string;
  color: number | null;
}

export interface TrackDetail {
  track: TrackRow;
  analysed: boolean;
  bpm: number | null;
  bpmCandidates: number[];
  tempoConfidence: number;
  driftMs: number;
  constantGrid: boolean;
  /** A locked grid is kept by re-analysis and refuses edits until unlocked. */
  gridLocked: boolean;
  beatsPerBar: number;
  firstBeat: number;
  beatPeriod: number;
  beats: number[];
  /** Pinned beats (warp markers), in seconds; empty on a steady grid. */
  warps: number[];
  key: KeyDto | null;
  keyConfidence: number;
  keySecond: KeyDto | null;
  tuningCents: number;
  lufs: number | null;
  truePeak: number | null;
  autoGainDb: number | null;
  energy: number | null;
  energyCurve: number[];
  energyCurveStart: number;
  sections: SectionDto[];
  cues: CueDto[];
  audible: [number, number];
  /** Where the track has a voice: [start, end] seconds. */
  vocals?: [number, number][];
  /** The beat helper's grid, waiting to be used or not. */
  gridSuggestion?: GridSuggestion | null;
}

/** A second opinion on a track's grid, from the beat helper. */
export interface GridSuggestion {
  /** What it hears differently, in plain words ("a different tempo"). */
  why: string;
  bpm: number;
  beatsPerBar: number;
}

/** How a built set's energy moves. */
export type SetShape = "warmUp" | "build" | "peak" | "journey" | "coolDown" | "steady";

export interface BuildSetRequest {
  /** Search for the tracks to choose from ("" for the whole library). */
  query: string;
  /** Only tracks in this playlist. */
  playlist?: number | null;
  minutes: number;
  shape: SetShape;
  /** The opening track. */
  seed?: number | null;
  /** 0 for the best set; another number for a different one from the same tracks. */
  variety?: number;
  /** Singing: whatever mixes best, never three singers in a row, or instrumentals only. */
  vocals?: VocalPlan;
}

export type VocalPlan = "any" | "breathe" | "instrumental";

/** A track that sounds like another: `score` 0..1. */
export interface SoundMatch {
  track: TrackRow;
  score: number;
}

/** Where search by sound stands. */
export interface SoundSearchStatus {
  /** This app can search by sound and the setting is on. */
  available: boolean;
  /** Tracks the listener has heard. */
  heard: number;
  /** Tracks whose files are there. */
  total: number;
}

export interface SuggestionRow {
  track: TrackRow;
  score: number;
  tempoChangePct: number | null;
  keyShift: number;
  reasons: string[];
  tags: string[];
}

/** A precise beat grid edit from the track editor. */
export interface GridEdit {
  /** A constant tempo. */
  bpm?: number;
  /** Seconds where a bar should start (the nearest beat moves there). */
  downbeatAt?: number;
  /** Moves the whole grid, in milliseconds (positive = later). */
  nudgeMs?: number;
  /** Seconds where a beat really is: the nearest beat line is pinned there. */
  warpAt?: number;
  /** Removes the pinned beat nearest these seconds. */
  unwarpAt?: number;
  /** Drops every pinned beat, back to one steady tempo. */
  straighten?: boolean;
  locked?: boolean;
}

export interface DeckInfo {
  deck: number;
  token: number;
  detail: TrackDetail;
  sampleRate: number;
}

export interface LoopDto {
  start: number;
  end: number;
  active: boolean;
  beats: number;
}

export interface DeckTele {
  loaded: boolean;
  /** The track has stems, so the stem controls work. */
  stems: boolean;
  token: number;
  playing: boolean;
  position: number;
  duration: number;
  remaining: number;
  bpm: number;
  baseBpm: number;
  rate: number;
  tempo: number;
  tempoRange: number;
  beat: number;
  beatsPerBar: number;
  keylock: boolean;
  keyShift: number;
  sync: boolean;
  master: boolean;
  phase: number;
  slip: boolean;
  slipPosition: number;
  reverse: boolean;
  cue: number;
  looping: LoopDto;
  peak: [number, number];
  rms: number;
  /** Bass below about 150 Hz after the fader (RMS), for spotting two basslines at once. */
  lowRms: number;
  /** Studio compressor gain reduction (dB, positive). */
  compGrDb: number;
  /** The safety loop is holding the end of the track so the music does not stop. */
  safetyLoop?: boolean;
  /** How far ducking turned the channel down (dB, positive). */
  duckDb: number;
  gateOpen: boolean;
}

export interface MasterTele {
  peak: [number, number];
  truePeakDb: number;
  momentaryLufs: number;
  shortTermLufs: number;
  correlation: number;
  limiterGrDb: number;
  /** Master glue compressor gain reduction (dB, positive). */
  glueGrDb: number;
  cuePeak: [number, number];
  clipped: boolean;
}

/** The library preview player. */
export interface PreviewTele {
  loaded: boolean;
  playing: boolean;
  position: number;
  duration: number;
  /** It played to the end since the previous snapshot. */
  ended: boolean;
  /** It plays in time with the decks (sync on and the track has a beat grid). */
  synced: boolean;
  /** Playback speed (1 = the track's own tempo). */
  rate: number;
}

export type PreviewRoute = "headphones" | "speakers";

export interface Telemetry {
  frame: number;
  decks: DeckTele[];
  master: MasterTele;
  mic: MicTele;
  preview: PreviewTele;
  clockBpm: number;
  masterDeck: number | null;
  recording: boolean;
  recordedSeconds: number;
  load: number;
  overruns: number;
  /** Bit n is set while sampler pad n plays. */
  samplerPlaying: number;
  /** Step the sampler's sequencer is on, or -1 while it is stopped. */
  sequencerStep: number;
  /** Spectrum-analyser bands (dB, 96 log-spaced bands from 20 Hz to 20 kHz) while one is open. */
  spectrum?: number[];
}

// ------------------------------------------------------------------ studio strips

export type BandShape = "bell" | "lowShelf" | "highShelf" | "lowCut" | "highCut" | "notch" | "bandPass";

export interface BandDto {
  enabled: boolean;
  shape: BandShape;
  freq: number;
  q: number;
  gainDb: number;
  /** Cuts only: 12, 24, 36 or 48 dB per octave. */
  slopeDb: number;
}

export interface CompDto {
  thresholdDb: number;
  ratio: number;
  kneeDb: number;
  attackMs: number;
  releaseMs: number;
  makeupDb: number;
  autoMakeup: boolean;
  sidechainHpfHz: number;
  mix: number;
}

export interface GateDto {
  thresholdDb: number;
  hysteresisDb: number;
  attackMs: number;
  holdMs: number;
  releaseMs: number;
  rangeDb: number;
}

/** A channel's (or the master's) studio insert chain. */
export interface StudioDto {
  gateOn: boolean;
  gate: GateDto;
  eqOn: boolean;
  bands: BandDto[];
  compOn: boolean;
  comp: CompDto;
  satOn: boolean;
  driveDb: number;
  width: number;
  outputDb: number;
}

/** What the spectrum analyser shows: nothing, the master, or a channel (0..3). */
export type ScopeSource = "off" | "master" | number;

export interface AudioStatus {
  device: string;
  isVirtual: boolean;
  sampleRate: number;
  bufferFrames: number | null;
  latencyMs: number;
  warning: string | null;
}

export interface DeviceInfo {
  id: string;
  name: string;
  host: string;
  max_channels: number;
  sample_rates: number[];
  default_sample_rate: number;
  buffer_range: [number, number] | null;
  is_default: boolean;
}

export interface Settings {
  device: string | null;
  bufferFrames: number;
  sampleRate: number | null;
  cueChannel: number | null;
  keyNotation: "camelot" | "openKey" | "standard";
  viewMode: "easy" | "pro";
  theme: "dark" | "light" | "system" | "lounge";
  decks: 2 | 4;
  explain: boolean;
  coach: boolean;
  /** New coach tips open by themselves; otherwise they wait behind the lightbulb. Only the UI reads it. */
  coachPopup?: boolean;
  recordFloat: boolean;
  autoGain: boolean;
  limiter: boolean;
  tempoRange: number;
  /** Opens the input device for the mic channel. */
  micEnabled: boolean;
  /** Input device id (null = the system's default). */
  micDevice: string | null;
  /** First input channel (0-based); with micStereo, this one and the next. */
  micChannel: number;
  micStereo: boolean;
  /** How knobs follow a drag: "linear" (up or right is more, the default), "aim" (point at the value) or "turn" (circle round it). */
  knobDrag?: "linear" | "aim" | "turn";
  /** Draws the main window from the new layout (a preview while it is being built). */
  layoutEngine?: boolean;
  /** A DJ controller is plugged in: set when MixIt connects one it knows, or by the person. The layout keeps its folds apart for each. */
  controllerConnected?: boolean;
  /** Connects DJ controllers (MIDI) as they are plugged in (on unless turned off). */
  midi?: boolean;
  /** Raising a channel fader from the bottom starts its deck; closing it stops and goes back to the cue. */
  faderStart?: boolean;
  /** Loops the end of the only track playing so the music never stops (on unless turned off). */
  safetyLoop?: boolean;
  /** Desktop: a text file that gets the track now playing (for streaming software). */
  nowPlayingFile?: string | null;
  /** The line written there: {artist} {title} {album} {genre} {label} {bpm} {key}. */
  nowPlayingFormat?: string;
  /** Cleans a voice mic: takes out the music it hears from the speakers and background noise. */
  micVoice?: boolean;
  /** Desktop: how hard the mic cleaner removes noise ("strong" adds about 30 ms, "light" about 10 ms). */
  micDenoise?: "strong" | "light" | "off";
  /** Desktop: split stems with the trained model (downloaded once) instead of the quick split. */
  trainedStems?: boolean;
  /** Let a trained listener hear each track (downloaded once), for search by sound. */
  /** Desktop: which trained splitter: the quick one, or the cleanest there is (very slow). */
  stemModel?: "htdemucs" | "bs-roformer-sw";
  /** After the trained splitter, a larger model takes the vocals out more cleanly (slow). */
  cleanVocals?: boolean;
  soundSearch?: boolean;
  beatHelper?: boolean;
  /** A small trained note listener turns the notes a pad plays into a sequencer pattern. */
  soundToNotes?: boolean;
  /** Make a track: a local helper (ACE-Step) makes new tracks from a description. */
  makeTrack?: boolean;
  /** Where the track maker is set up (empty: in the models folder). */
  makeTrackFolder?: string | null;
  /** Ask MixIt: the command palette also understands requests typed in plain words. */
  ask?: boolean;
  /** Looks for new code in the checkout MixIt was built from, a little after it starts. */
  checkUpdates?: boolean;
  /** The checkout Update pulls and builds (empty: the one this copy was built from). */
  updateSource?: string | null;
}

/** Where updating from the source checkout stands. */
export interface UpdateStatus {
  /** Update can rebuild and replace this app. */
  canInstall: boolean;
  /** Why not, in plain words (also when checking failed). */
  problem: string | null;
  source: string;
  branch: string;
  /** Short commit ids: what's running and the newest on the branch. */
  current: string;
  latest: string;
  /** Subjects of the new commits, newest first (at most 20). */
  changes: string[];
  waiting: number;
  running: boolean;
}

/** The mic channel, as the engine reports it. */
export interface MicTele {
  connected: boolean;
  /** Audio is arriving. */
  live: boolean;
  onAir: boolean;
  /** After gain, low cut, gate and EQ, before the volume (linear). */
  peak: [number, number];
  rms: number;
  /** How far talk-over is turning the music down (dB, 0 or below). */
  duckDb: number;
  gateOpen: boolean;
  /** The delay the mic adds on top of the output's. */
  latencyMs: number;
  driftPpm: number;
  underruns: number;
  capturing: boolean;
  capturedSeconds: number;
}

/** The input device the mic channel is connected to. */
export interface MicStatus {
  device: string;
  sampleRate: number;
  channels: number;
  bufferFrames: number | null;
  channel: number;
  stereo: boolean;
  /** Desktop: what the cleaner does to the mic, in plain words (null: as it is). */
  cleaning?: string | null;
  /** Why the mic is not cleaned although that was asked for. */
  cleaningProblem?: string | null;
  /** The delay the cleaner adds (ms). */
  cleanDelayMs?: number;
}

export interface MicState {
  status: MicStatus | null;
  /** Why the mic could not be opened. */
  error: string | null;
  /** The device went away (unplugged). */
  lost: boolean;
}

/** A finished mic recording, ready for a pad or the library. */
export interface MicTake {
  path: string;
  seconds: number;
}

export interface ParamSpec {
  min: number;
  max: number;
  default: number;
  unit: "None" | "Decibels" | "Hertz" | "Percent" | "Milliseconds" | "Seconds" | "Beats" | "Semitones" | string;
  /** "Linear" | "Logarithmic" | "Centered" | "Fader" | { Power: n } */
  taper: string | { Power: number };
  smoothing_ms: number;
  step: number;
}

export type ActionKind =
  | { type: "trigger" }
  | { type: "momentary" }
  | { type: "toggle" }
  | { type: "continuous"; spec: ParamSpec }
  | { type: "choice"; options: string[]; default: number };

export interface ActionSpec {
  id: string;
  label: string;
  group: string;
  kind: ActionKind;
  explain: string;
  easy: boolean;
  shortcut: string | null;
  glossary: string | null;
}

export type ActionInput =
  | { type: "press" }
  | { type: "release" }
  | { type: "value"; value: number }
  | { type: "set"; value: boolean }
  | { type: "choice"; value: number };

/** A DJ controller MixIt has connected. */
export interface MidiDevice {
  port: string;
  /** Its mapping's name (the port's own name for a controller MixIt does not know). */
  name: string;
  /** A built-in or saved mapping matched it, or controls were taught on it. */
  known: boolean;
  controls: number;
  lights: number;
  /** Controls taught by moving them: "note 1 0x0B" → action id. */
  learned: { control: string; action: string }[];
}

export interface MidiStatus {
  enabled: boolean;
  devices: MidiDevice[];
  /** What the next control moved will drive, while learning. */
  learning: string | null;
  /** Controllers that would not open, with why. */
  errors: string[];
}

/** A controller's action. `sent`: the engine has it already, the UI only mirrors it. */
export interface MidiAction {
  id: string;
  input: ActionInput;
  sent: boolean;
}

export interface MidiLearned {
  target: string;
  control: string;
  device: string;
}

export interface TransitionInfo {
  id: string;
  name: string;
  explain: string;
  beats: number;
}

export interface AppInfo {
  version: string;
  /** The git commit this copy was built from ("" when it wasn't built from a checkout). */
  builtFrom?: string;
  dbPath: string;
  recordingsDir: string;
  projectsDir: string;
  audio: AudioStatus;
  settings: Settings;
  registry: ActionSpec[];
  transitions: TransitionInfo[];
  fxTypes: string[];
  decks: (DeckInfo | null)[];
  kit: KitSound[];
  pads: PadInfo[];
}

/** A sound in the built-in sampler kit. */
export interface KitSound {
  id: string;
  name: string;
  bpm: number | null;
  mode: number;
  color: number;
}

export type PadSource =
  | { type: "empty" }
  | { type: "kit"; id: string }
  | { type: "file"; path: string }
  | { type: "track"; trackId: number; start: number | null; seconds: number | null };

export interface PadInfo {
  pad: number;
  name: string;
  source: PadSource;
  seconds: number;
  bpm: number | null;
  /** 0 one-shot, 1 gate (plays while held), 2 loop. */
  mode: number;
  gainDb: number;
  pan: number;
  sync: boolean;
  quantized: boolean;
  color: number;
  error: string | null;
}

/** The sampler's step sequencer: one row of steps per pad. */
export interface SequencerDto {
  on: boolean;
  /** Steps in the pattern (1 to 64). */
  steps: number;
  /** Length of one step in beats (0.25 = sixteenth notes). */
  stepBeats: number;
  /** 0 = straight, 0.5 = full triplet feel. */
  swing: number;
  /** pads[p][s]: whether pad p plays on step s. */
  pads: boolean[][];
  /** pitches[p][s]: how far pad p is pitched on step s, in semitones (missing = 0). */
  pitches?: number[][];
}

/** A note heard in a sound: when (s), how long (s), which key (MIDI number) and how clearly (0 to 1). */
export interface HeardNote {
  start: number;
  length: number;
  pitch: number;
  strength: number;
}

/** The notes a pad's sound plays, with its length (s) and tempo if known. */
export interface PadNotes {
  notes: HeardNote[];
  seconds: number;
  bpm: number | null;
}

export interface PadPatch {
  name?: string;
  mode?: number;
  gainDb?: number;
  pan?: number;
  sync?: boolean;
  quantized?: boolean;
  color?: number;
  /** 0 clears the tempo. */
  bpm?: number;
}

export interface LibraryStats {
  tracks: number;
  analysed: number;
  pending: number;
  failed: number;
  missing: number;
  playlists: number;
  total_seconds: number;
}

export interface PlaylistDto {
  id: number;
  parent: number | null;
  name: string;
  kind: "folder" | "list" | "smart";
  query: string | null;
  count: number;
  duration: number;
}

/** A past set: one session of the app that played at least one track. */
export interface SessionDto {
  id: number;
  name: string;
  startedAt: number;
  tracks: number;
  firstPlayed: number;
  lastPlayed: number;
}

export interface HistoryEntry {
  track_id: number | null;
  played_at: number;
  deck: number | null;
  title: string;
  artist: string;
}

/** Where Make a track stands: set up or not, its helper running, uv found. */
export interface MakeStatus {
  enabled: boolean;
  installed: boolean;
  folder: string;
  running: boolean;
  uv: boolean;
  /** The line that installs uv, for a terminal. */
  uvInstall: string;
  busy: boolean;
}

/** A track to make: the sound in words, words to sing (empty: instrumental), tempo, key and length. */
export interface MakeRequest {
  description: string;
  lyrics: string;
  bpm: number | null;
  key: string | null;
  seconds: number;
  name: string;
}

/** What to finish a recorded mix like: club or streaming level, or a track's sound. */
export type FinishTarget = { kind: "club" } | { kind: "streaming" } | { kind: "like"; path: string };

export interface JobProgress {
  kind: "scan" | "analyze" | "render" | "import" | "copy" | "stems" | "update" | "finish" | "make";
  done: number;
  total: number;
  message: string;
  finished: boolean;
  error: string | null;
}

export interface TrackEdit {
  title?: string;
  artist?: string;
  album?: string;
  genre?: string;
  label?: string;
  comment?: string;
  rating?: number;
  color?: number | null;
  bpm?: number | null;
  energy?: number | null;
  year?: number | null;
}

export interface WriteTagsResult {
  written: number;
  /** [track id, why] for files that could not be written. */
  failed: [number, string][];
}

// --- Mix projects (crates/mixit-project, serialised as-is) ---

export type CurveShape = "Linear" | "Smooth" | "Power" | "Hold";
export type ProjectParam = "Volume" | "EqLow" | "EqMid" | "EqHigh" | "Filter" | "FxMix" | "Pan" | "Space" | "Echo";

export interface AutomationPoint {
  beat: number;
  value: number;
  curve: CurveShape;
}

export interface AutomationLane {
  param: ProjectParam;
  points: AutomationPoint[];
}

export interface TrackRef {
  hash: string | null;
  path: string | null;
  title: string;
  artist: string;
  bpm: number;
  key: unknown;
  duration: number;
}

export interface Clip {
  id: number;
  track: TrackRef;
  lane: number;
  start: number;
  length: number;
  source_start: number;
  key_shift: number;
  keylock: boolean;
  gain_db: number;
  lanes: AutomationLane[];
  fx: { kind: number; beats: number } | null;
  name: string;
  /** Plays the clip's range of the track backwards. */
  reverse?: boolean;
}

export interface TempoSegment {
  start_beat: number;
  bpm: number;
  end_bpm: number;
}

export interface MixProject {
  version: number;
  name: string;
  tempo: { segments: TempoSegment[]; time_signatures: unknown[] };
  clips: Clip[];
  markers: { beat: number; label: string }[];
  master_gain_db: number;
  /** Studio strip per lane (deck); missing entries leave the sound unchanged. */
  strips?: StudioDto[];
  master_strip?: StudioDto | null;
  returns?: ProjectReturns;
  /** Mute and solo per lane (deck); missing entries are heard. */
  lane_states?: { muted: boolean; solo: boolean }[];
  next_id: number;
}

/** The shared reverb and echo a project's lanes send to. */
export interface ProjectReturns {
  space_level_db: number;
  space_size: number;
  echo_level_db: number;
  echo_feedback: number;
  echo_beats: number;
}

export interface AutomixRequest {
  transition: string;
  tempo: string;
  overlap: number;
  harmonic: boolean;
  reorder: boolean;
  energy: "steady" | "up" | "down";
  name: string;
}

export interface WaveformData {
  sampleRate: number;
  framesPerColumn: number;
  /** 5 bytes per column: peak, rms, low, mid, high. */
  columns: Uint8Array;
}

// ------------------------------------------------------------------ sound editor

/** One step of a non-destructive sound edit. Times are seconds in the sound as it is at
 * that step. */
export type EditOp =
  | { op: "trim"; start: number; end: number }
  | { op: "delete"; start: number; end: number }
  | { op: "copy"; start: number; end: number }
  | { op: "paste"; at: number }
  | { op: "silence"; start: number; end: number }
  | { op: "insertSilence"; at: number; seconds: number }
  | { op: "fade"; start: number; end: number; fadeIn: boolean; shape: FadeShape }
  | { op: "gain"; start: number; end: number; db: number }
  | { op: "normalize"; to: "peak" | "loudness"; level: number }
  | { op: "reverse"; start: number; end: number }
  | { op: "trimSilence"; thresholdDb: number }
  | { op: "removeDc" };

export type FadeShape = "linear" | "smooth" | "power" | "exponential";

/** An edited sound, summarised for drawing. */
export interface SoundView {
  seconds: number;
  sampleRate: number;
  /** [min, max] per bin over the whole sound. */
  peaks: [number, number][];
  /** Integrated loudness (LUFS; −99 when too short to measure) and peak (dBFS). */
  lufs: number;
  peakDb: number;
}

export interface SoundOpened {
  id: number;
  name: string;
  view: SoundView;
}

/** A connected screen, in physical pixels (desktop app only). */
export interface Screen {
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  scale: number;
}

/** Where a window of the new layout goes, in physical pixels (desktop app only). */
export interface WinPlace {
  x: number;
  y: number;
  w: number;
  h: number;
  /** Maximised on its screen, full screen, or exactly this rectangle. */
  fill: "max" | "full" | "rect";
}

/** Where a window of the new layout is, as the system reports it after the person moves it. */
export interface WinReport {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  maximized: boolean;
  fullscreen: boolean;
}

/** What the app's windows tell each other (desktop app only). */
export type WindowMessage =
  | { kind: "move"; part: string; screen: string | null }
  | { kind: "hello" }
  | { kind: "sync"; store: string; patch: Record<string, unknown> }
  | { kind: "run"; id: string }
  // The new layout (store/layoutShare.ts). The layout and operation are checked where they arrive.
  /** The main window's layout, numbered: a window draws only a higher number than it last drew. */
  | { kind: "layout"; seq: number; layout: unknown }
  /** A layout window opened (or reloaded) and wants the layout. */
  | { kind: "layout-hello"; win: string }
  /** A layout window asks the main window to make a change. */
  | { kind: "layout-intent"; id: string; from: string; basedOn: number; op: unknown; undo?: boolean }
  /** The main window made an undoable change a window asked for: the token undoes it. */
  | { kind: "layout-done"; id: string; to: string; token: string }
  /** A window asks the main window to undo a change. */
  | { kind: "layout-undo"; from: string; token: string }
  /** The main window turned a change down, with the reason in plain words. */
  | { kind: "layout-refused"; id: string; to: string; reason: string }
  /** Edit layout mode is on or off in every window (from the main window). */
  | { kind: "layout-edit"; on: boolean }
  /** A layout window asks to turn Edit layout mode on or off, or to undo or redo a step in it. */
  | { kind: "layout-edit-ask"; on: boolean }
  | { kind: "layout-step"; step: "undo" | "redo" }
  /** A layout window's size in its own CSS pixels, for the rules about what fits. */
  | { kind: "layout-size"; win: string; w: number; h: number };
