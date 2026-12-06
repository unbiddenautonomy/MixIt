// DJ controllers on the UI side: what the desktop app connected, what a controller did
// (the engine already has its engine actions, the UI mirrors them; app actions run here
// as a key press would), and teaching a controller by clicking a control on screen and
// then moving the one on the controller.
import { create } from "zustand";
import { toast } from "sonner";
import { backend, type Unlisten } from "../backend";
import type { MidiAction, MidiStatus } from "../backend/types";
import { useApp } from "../store/app";
import { act, findAction, mirror } from "./actions";
import { handleShortcut, updateSettings } from "./appCommands";
import { canBrowse } from "./browse";
import { isMainWindow } from "./screens";

/** Teaching a controller: picking a control on screen, then waiting for the hardware. */
export type Learn = { phase: "pick" } | { phase: "move"; target: string };

interface ControllersState {
  status: MidiStatus;
  learn: Learn | null;
  /** MixIt said a controller is plugged in (so it may say so again when it goes). */
  autoSaid: boolean;
  set: (p: Partial<ControllersState>) => void;
}

export const useControllers = create<ControllersState>((set) => ({
  status: { enabled: true, devices: [], learning: null, errors: [] },
  learn: null,
  autoSaid: false,
  set: (p) => set(p),
}));

/** Acts on what a controller did. The main window acts on everything; the browse knob
 * goes to whichever window shows the library (the pick is shared between windows). */
export function runMidi(actions: MidiAction[], main = isMainWindow) {
  for (const a of actions) {
    const browsing = a.id === "app.browse_down" || a.id === "app.browse_up";
    if (browsing ? !canBrowse() : !main) continue;
    if (a.sent) {
      mirror(a.id, a.input);
      continue;
    }
    if (a.input.type === "release" && (a.id.startsWith("app.") || a.id.endsWith(".load") || a.id === "global.record" || /\.hotcue\.\d+\.delete$/.test(a.id))) continue;
    if (a.input.type === "press" && handleShortcut(a.id)) continue;
    if (a.id.startsWith("app.")) continue;
    void act(a.id, a.input);
  }
}

/** A name for what a control drives: "Deck A: Volume", "Jog wheel A (touch)". */
export function targetName(target: string): string {
  const jog = /^jog\.([A-D])(?:\.(touch|bend|search))?$/.exec(target);
  if (jog) return `Jog wheel ${jog[1]}${jog[2] === "touch" ? " (touching the top)" : jog[2] === "bend" ? " (the rim)" : jog[2] === "search" ? " (with Shift: search)" : " (turning the top)"}`;
  if (target === "shift") return "Shift button";
  const step = /^step:(.+):(.+)$/.exec(target);
  if (step) return `${targetName(step[1])} / ${targetName(step[2])}`;
  const spec = findAction(target);
  if (!spec) return target;
  return spec.group && spec.group !== "App" && spec.group !== "Global" ? `${spec.group}: ${spec.label}` : spec.label;
}

/** Says the layout's "playing with a DJ controller" when one MixIt knows is plugged in,
 * and takes it back when it goes (only if MixIt said it). */
function followDevices(s: MidiStatus) {
  const st = useControllers.getState();
  const settings = useApp.getState().settings;
  if (!settings || !isMainWindow) return;
  const known = s.devices.some((d) => d.known);
  if (known && !settings.controllerConnected) {
    st.set({ autoSaid: true });
    void updateSettings({ controllerConnected: true });
  } else if (!known && st.autoSaid && settings.controllerConnected) {
    st.set({ autoSaid: false });
    void updateSettings({ controllerConnected: false });
  }
}

/** Starts teaching: the next control clicked on screen is the one to teach. */
export function startLearn() {
  if (useControllers.getState().status.devices.length === 0) {
    toast.message("Plug in your controller first", { description: "MixIt looks for controllers every second, so it shows up here a moment after you plug it in." });
    return;
  }
  useControllers.getState().set({ learn: { phase: "pick" } });
  useApp.getState().set({ settingsOpen: false, settingsTab: null });
}

/** Teaches one control: the next one moved on the controller drives `target`. */
export function learnTarget(target: string) {
  useControllers.getState().set({ learn: { phase: "move", target } });
  void backend().midiLearn(target).catch((e) => toast.error(e instanceof Error ? e.message : String(e)));
}

export function stopLearn() {
  if (useControllers.getState().learn?.phase === "move") void backend().midiLearnCancel().catch(() => undefined);
  useControllers.getState().set({ learn: null });
}

/** While picking, a click on any control picks it instead of using it. */
function pickListener(e: Event) {
  const learn = useControllers.getState().learn;
  if (!learn || learn.phase !== "pick") return;
  const el = e.target instanceof Element ? e.target : null;
  if (!el || el.closest("[data-learn-bar]")) return;
  const ctl = el.closest<HTMLElement>("[data-action]");
  e.preventDefault();
  e.stopPropagation();
  if (e.type !== "click") return;
  const id = ctl?.dataset.action;
  if (id && findAction(id)) learnTarget(id);
  else toast.message("That isn't a control MixIt can teach. Click a button, knob or fader.");
}

export function installControllers(): Unlisten {
  const b = backend();
  void b
    .midiStatus()
    .then((s) => {
      useControllers.getState().set({ status: s });
      followDevices(s);
    })
    .catch(() => undefined);
  const events = ["pointerdown", "mousedown", "click"];
  for (const t of events) document.addEventListener(t, pickListener, true);
  const offs = [
    b.onMidi((a) => runMidi(a)),
    b.onMidiDevices((s) => {
      const st = useControllers.getState();
      st.set({ status: s });
      // Learning ended on the app's side (the controller went away): back to picking.
      if (st.learn?.phase === "move" && s.learning === null && s.devices.length === 0) st.set({ learn: null });
      followDevices(s);
    }),
    b.onMidiLearned((l) => {
      const st = useControllers.getState();
      if (st.learn) st.set({ learn: { phase: "pick" } });
      if (isMainWindow) toast.success(`${targetName(l.target)} is on your controller`, { description: `Taught to ${l.device} (${l.control}). Click another control to teach it, or press Done.` });
    }),
  ];
  return () => {
    for (const t of events) document.removeEventListener(t, pickListener, true);
    offs.forEach((f) => f());
  };
}
