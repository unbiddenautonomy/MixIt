// The Mac menu bar (lib/macMenu.ts): built from the registry, ⌘ chords only, the edit
// keys left to the system, and a chord the menu answers to left alone by the keyboard.
import { describe, expect, it } from "vitest";
import type { ActionSpec } from "../backend/types";
import { MENU_ONLY, menuAccelerator, menuSpec, type MenuEntry } from "../lib/macMenu";
import { BUILT_INS } from "../lib/layout/presets";
import registryJson from "./fixtures/registry.json";

const SHORTCUTS: Record<string, string> = {
  "app.settings": "Mod+,",
  "app.palette": "Mod+K",
  "app.layout_edit": "Mod+Shift+L",
  "app.undo": "Mod+Z",
  "app.select_all": "Mod+A",
  "global.record": "Mod+R",
  "app.workspace.mix": "Mod+5",
  "app.autodj": "Shift+D",
};
const registry = (registryJson as ActionSpec[]).map((a) => ({ ...a, shortcut: SHORTCUTS[a.id] ?? null }));

const commands = (entries: MenuEntry[]): Extract<MenuEntry, { kind: "command" }>[] => entries.flatMap((e) => (e.kind === "command" ? [e] : e.kind === "submenu" ? commands(e.entries) : []));

describe("the Mac menu bar", () => {
  it("turns only ⌘ chords into menu keys, and leaves the edit keys to the system", () => {
    expect(menuAccelerator("Mod+Shift+L")).toBe("CmdOrCtrl+Shift+L");
    expect(menuAccelerator("Mod+,")).toBe("CmdOrCtrl+,");
    for (const k of ["Mod+Z", "Mod+Shift+Z", "Mod+C", "Mod+X", "Mod+V", "Mod+A", "X", "Shift+D", "Space", null]) expect(menuAccelerator(k), String(k)).toBeNull();
  });

  it("has the usual menus, every item is something MixIt can do, and the keys it owns are its own", () => {
    const spec = menuSpec(registry);
    expect(spec.menus.map((m) => m.text)).toEqual(["MixIt", "File", "Edit", "View", "Mix", "Window", "Help"]);
    const ids = new Set(registry.map((a) => a.id));
    const all = spec.menus.flatMap((m) => commands(m.entries));
    for (const c of all) expect(ids.has(c.id) || c.id === MENU_ONLY.updates || c.id.startsWith("layout.preset."), c.id).toBe(true);
    // No item twice.
    expect(new Set(all.map((c) => c.id)).size).toBe(all.length);
    expect(all.filter((c) => c.id.startsWith("layout.preset.")).map((c) => c.id)).toEqual(BUILT_INS.map((b) => MENU_ONLY.layout(b.id)));
    expect(all.find((c) => c.id === "app.settings")).toMatchObject({ text: "Settings…", accelerator: "CmdOrCtrl+," });
    expect(all.find((c) => c.id === "app.autodj")?.accelerator).toBeUndefined();
    expect([...spec.keys].sort()).toEqual(["MOD+,", "MOD+5", "MOD+K", "MOD+R", "MOD+SHIFT+L"]);
    // The Edit menu is the system's own.
    expect(spec.menus.find((m) => m.text === "Edit")!.entries.every((e) => e.kind !== "command")).toBe(true);
  });

  it("leaves out what the registry doesn't have", () => {
    const spec = menuSpec(registry.filter((a) => a.id !== "app.coach"));
    expect(spec.menus.flatMap((m) => commands(m.entries)).some((c) => c.id === "app.coach")).toBe(false);
  });

  it("the keyboard leaves a chord the menu answers to alone, so it runs once", async () => {
    const { installKeyboard, menuKeys } = await import("../lib/keyboard");
    const { useApp } = await import("../store/app");
    const { setBackendForTests } = await import("../backend");
    setBackendForTests({ action: async () => {} } as never);
    const spec = (id: string, shortcut: string) => ({ id, label: id, group: "App", kind: { type: "trigger" }, explain: "", easy: true, shortcut, glossary: null });
    useApp.setState({ registry: [spec("app.palette", "Mod+K"), spec("app.view_mode", "Mod+E")] as never, workspace: "mix" });
    const ran: string[] = [];
    const off = installKeyboard((id) => (ran.push(id), true));
    const press = (key: string) => {
      const e = new KeyboardEvent("keydown", { key, code: `Key${key.toUpperCase()}`, ctrlKey: true, metaKey: true, bubbles: true, cancelable: true });
      window.dispatchEvent(e);
      window.dispatchEvent(new KeyboardEvent("keyup", { key, code: `Key${key.toUpperCase()}`, ctrlKey: true, metaKey: true }));
      return e.defaultPrevented;
    };
    menuKeys.add("MOD+K");
    expect(press("k")).toBe(false);
    expect(press("e")).toBe(true);
    expect(ran).toEqual(["app.view_mode"]);
    menuKeys.clear();
    expect(press("k")).toBe(true);
    expect(ran).toEqual(["app.view_mode", "app.palette"]);
    off();
  });
});
