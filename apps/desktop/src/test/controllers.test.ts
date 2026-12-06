import { beforeEach, describe, expect, it, vi } from "vitest";
import { DemoBackend } from "../backend/demo";
import { setBackendForTests } from "../backend";
import { runMidi, targetName, useControllers } from "../lib/controllers";
import { registerBrowser } from "../lib/browse";
import { useApp } from "../store/app";
import { useLibrary } from "../store/library";

vi.mock("sonner", () => ({ toast: Object.assign(vi.fn(), { message: vi.fn(), success: vi.fn(), error: vi.fn(), warning: vi.fn() }) }));

describe("a DJ controller", () => {
  let b: DemoBackend;
  beforeEach(async () => {
    b = new DemoBackend();
    setBackendForTests(b);
    const info = await b.appInfo();
    useApp.getState().set({ registry: info.registry, settings: info.settings, decks: [null, null, null, null] });
    useLibrary.getState().set({ rows: await b.search(""), selected: [] });
    useControllers.getState().set({ learn: null });
  });

  it("moves the mixer on screen when its faders reach the engine", () => {
    const spy = vi.spyOn(b, "action");
    runMidi([{ id: "mixer.A.fader", input: { type: "value", value: 0.25 }, sent: true }], true);
    expect(useApp.getState().mixer.channels[0].fader).toBe(0.25);
    // The engine has it already: the UI does not send it again.
    expect(spy).not.toHaveBeenCalled();
  });

  it("sends what the app handles through the app", async () => {
    const spy = vi.spyOn(b, "action");
    runMidi([{ id: "deck.A.key_sync", input: { type: "press" }, sent: false }], true);
    expect(spy).toHaveBeenCalledWith("deck.A.key_sync", { type: "press" });
    // Only the main window acts.
    spy.mockClear();
    runMidi([{ id: "deck.A.key_sync", input: { type: "press" }, sent: false }], false);
    expect(spy).not.toHaveBeenCalled();
  });

  it("browses the library and loads the pick", async () => {
    const moves: number[] = [];
    const off = registerBrowser((s) => moves.push(s));
    runMidi([{ id: "app.browse_down", input: { type: "press" }, sent: false }, { id: "app.browse_down", input: { type: "release" }, sent: false }, { id: "app.browse_up", input: { type: "press" }, sent: false }], false);
    expect(moves).toEqual([1, -1]);
    off();
    const track = useLibrary.getState().rows[0];
    useLibrary.getState().set({ selected: [track.id] });
    const load = vi.spyOn(b, "loadTrack");
    runMidi([{ id: "deck.B.load", input: { type: "press" }, sent: false }, { id: "deck.B.load", input: { type: "release" }, sent: false }], true);
    await vi.waitFor(() => expect(load).toHaveBeenCalledWith(1, track.id));
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("names what each control drives", () => {
    expect(targetName("mixer.A.fader")).toBe("Mixer A: Volume");
    expect(targetName("jog.B.touch")).toBe("Jog wheel B (touching the top)");
    expect(targetName("shift")).toBe("Shift button");
  });

  it("is taught by clicking a control and moving one", async () => {
    vi.useFakeTimers();
    try {
      // The demo has a pretend controller only with ?controller; give it one.
      (b as unknown as { midi: { devices: unknown[] } }).midi.devices = [{ port: "Demo controller", name: "Demo controller", known: false, controls: 0, lights: 0, learned: [] }];
      const learned: string[] = [];
      b.onMidiLearned((l) => learned.push(`${l.target} ${l.control}`));
      await b.midiLearn("deck.A.play");
      await vi.advanceTimersByTimeAsync(600);
      expect(learned).toEqual(["deck.A.play note 1 0x10"]);
      const s = await b.midiStatus();
      expect(s.devices[0].known).toBe(true);
      await b.midiForget("Demo controller", "note 1 0x10");
      expect((await b.midiStatus()).devices[0].learned).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });
});
