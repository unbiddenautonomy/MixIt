// The menu bar on a Mac: MixIt, File, Edit, View, Mix, Window and Help, built from the
// action registry so each item does what its shortcut and the command palette do, and
// shows the same keys. Only ⌘ chords go on menu items as keys: the deck keys are single
// letters, and a menu that took those would stop them being typed into the search box.
//
// While the menu is up it owns its ⌘ chords: the keyboard handler leaves them alone
// (`menuKeys`), so a chord runs once, from the menu, whichever of the page and the menu
// macOS asks first. Undo, Redo, Cut, Copy, Paste and Select All stay the system's own, as
// they were with the default menu, so they keep working in text fields and in Arrange.
import type { MenuItem as NativeItem, PredefinedMenuItem as NativePredefined, Submenu as NativeSubmenu } from "@tauri-apps/api/menu";
import type { ActionSpec } from "../backend/types";
import { BUILT_INS } from "./layout/presets";

export type MenuEntry =
  | { kind: "command"; id: string; text: string; accelerator?: string }
  | { kind: "native"; item: "Undo" | "Redo" | "Cut" | "Copy" | "Paste" | "SelectAll" | "Minimize" | "Maximize" | "Fullscreen" | "Hide" | "HideOthers" | "ShowAll" | "CloseWindow" | "Quit" | "Services" | "BringAllToFront" | "About" }
  | { kind: "separator" }
  | { kind: "submenu"; id: string; text: string; entries: MenuEntry[] };

export interface MenuSpec {
  menus: { id: string; text: string; entries: MenuEntry[] }[];
  /** The key names (as `keyName` writes them, upper case) that menu items answer to. */
  keys: Set<string>;
}

/** Chords the system's Edit menu or a part of the app answers to by itself (text fields, Arrange's clips). */
const LEFT_TO_THE_PAGE = new Set(["MOD+Z", "MOD+SHIFT+Z", "MOD+C", "MOD+X", "MOD+V", "MOD+A", "MOD+D", "MOD+B", "MOD+Y"]);

/** Menu items that aren't registry actions. */
export const MENU_ONLY = { updates: "menu.updates", layout: (id: string) => `layout.preset.${id}` };

/** A registry shortcut as a menu key ("Mod+Shift+L" → "CmdOrCtrl+Shift+L"), or null when it stays with the page. */
export function menuAccelerator(shortcut: string | null | undefined): string | null {
  if (!shortcut || !shortcut.startsWith("Mod+")) return null;
  if (LEFT_TO_THE_PAGE.has(shortcut.toUpperCase())) return null;
  return shortcut.replace(/^Mod\+/, "CmdOrCtrl+");
}

/** What the menu bar holds, given the registry. Actions the registry doesn't have are left out. */
export function menuSpec(registry: ActionSpec[]): MenuSpec {
  const byId = new Map(registry.map((a) => [a.id, a]));
  const keys = new Set<string>();
  const cmd = (id: string, text?: string): MenuEntry[] => {
    const a = byId.get(id);
    if (!a) return [];
    const accelerator = menuAccelerator(a.shortcut) ?? undefined;
    if (accelerator && a.shortcut) keys.add(a.shortcut.toUpperCase());
    return [{ kind: "command", id, text: text ?? a.label, ...(accelerator ? { accelerator } : {}) }];
  };
  const sep: MenuEntry = { kind: "separator" };
  const native = (item: Extract<MenuEntry, { kind: "native" }>["item"]): MenuEntry => ({ kind: "native", item });
  const layouts: MenuEntry = {
    kind: "submenu",
    id: "menu.layouts",
    text: "Layouts",
    entries: BUILT_INS.map((b) => ({ kind: "command", id: MENU_ONLY.layout(b.id), text: b.id === "standard" ? "Standard (back to default)" : b.name })),
  };
  const menus: MenuSpec["menus"] = [
    {
      id: "menu.app",
      text: "MixIt",
      entries: [native("About"), sep, ...cmd("app.settings", "Settings…"), { kind: "command", id: MENU_ONLY.updates, text: "Check for updates…" }, sep, native("Services"), sep, native("Hide"), native("HideOthers"), native("ShowAll"), sep, native("Quit")],
    },
    {
      id: "menu.file",
      text: "File",
      entries: [...cmd("app.open", "Open mix project…"), ...cmd("app.save"), ...cmd("app.save_as", "Save mix project as…"), sep, ...cmd("global.record", "Record the mix"), sep, native("CloseWindow")],
    },
    { id: "menu.edit", text: "Edit", entries: [native("Undo"), native("Redo"), sep, native("Cut"), native("Copy"), native("Paste"), native("SelectAll")] },
    {
      id: "menu.view",
      text: "View",
      entries: [
        ...cmd("app.palette", "Command palette…"),
        ...cmd("app.view_mode"),
        ...cmd("app.coach"),
        sep,
        ...cmd("app.workspace.mix"),
        ...cmd("app.workspace.library"),
        ...cmd("app.workspace.arrange"),
        sep,
        ...cmd("app.tools"),
        ...cmd("app.tools_full"),
        ...cmd("app.sampler"),
        ...cmd("app.sequencer"),
        sep,
        ...cmd("app.layout_edit"),
        layouts,
        ...cmd("app.controller"),
        sep,
        native("Fullscreen"),
      ],
    },
    {
      id: "menu.mix",
      text: "Mix",
      entries: [...cmd("app.autodj"), ...cmd("app.mix_it"), ...cmd("app.hear_mix"), ...cmd("app.rehearse_set"), sep, ...cmd("app.assistant"), ...cmd("app.feedback")],
    },
    { id: "menu.window", text: "Window", entries: [native("Minimize"), native("Maximize"), sep, native("BringAllToFront")] },
    { id: "menu.help", text: "Help", entries: [...cmd("app.guide"), ...cmd("app.tour")] },
  ];
  return { menus, keys };
}

/** Builds the native menu from a spec. `run` gets each command item's id. */
async function build(spec: MenuSpec, run: (id: string) => void) {
  const { Menu, Submenu, MenuItem, PredefinedMenuItem } = await import("@tauri-apps/api/menu");
  const make = async (e: MenuEntry): Promise<NativeItem | NativeSubmenu | NativePredefined> => {
    switch (e.kind) {
      case "command":
        return MenuItem.new({ id: e.id, text: e.text, accelerator: e.accelerator, action: () => run(e.id) });
      case "separator":
        return PredefinedMenuItem.new({ item: "Separator" });
      case "native":
        return PredefinedMenuItem.new({ item: e.item === "About" ? { About: { name: "MixIt" } } : e.item });
      case "submenu":
        return Submenu.new({ id: e.id, text: e.text, items: await Promise.all(e.entries.map(make)) });
    }
  };
  const subs = await Promise.all(spec.menus.map(async (m) => Submenu.new({ id: m.id, text: m.text, items: await Promise.all(m.entries.map(make)) })));
  const menu = await Menu.new({ items: subs });
  await menu.setAsAppMenu();
  // macOS lists the open windows under Window, and puts its search field under Help.
  await subs.find((_, i) => spec.menus[i].id === "menu.window")?.setAsWindowsMenuForNSApp();
  await subs.find((_, i) => spec.menus[i].id === "menu.help")?.setAsHelpMenuForNSApp();
}

/**
 * Puts up the menu bar (the Mac app's main window only) and keeps it in step with the
 * registry. `owned` is filled with the chords the menu answers to, for the keyboard
 * handler to leave alone. Returns a stop function.
 */
export function installMacMenu(opts: { registry: () => ActionSpec[]; subscribe: (cb: () => void) => () => void; run: (id: string) => void; owned: Set<string> }): () => void {
  let stopped = false;
  let shown: ActionSpec[] | null = null;
  const refresh = () => {
    const registry = opts.registry();
    if (stopped || registry === shown || !registry.length) return;
    shown = registry;
    const spec = menuSpec(registry);
    build(spec, opts.run)
      .then(() => {
        if (stopped) return;
        opts.owned.clear();
        for (const k of spec.keys) opts.owned.add(k);
      })
      .catch((e) => console.warn("MixIt couldn't set up the menu bar:", e));
  };
  refresh();
  const off = opts.subscribe(refresh);
  return () => {
    stopped = true;
    opts.owned.clear();
    off();
  };
}
