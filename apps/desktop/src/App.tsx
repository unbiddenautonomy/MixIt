// The app shell: connects to the backend, wires its events into the stores, installs the
// keyboard map, and lays out the three workspaces.
import clsx from "clsx";
import { checkSoonAfterStart, updateFinished } from "./lib/update";
import { clearArtwork } from "./lib/artwork";
import { installRegistry } from "./lib/shortcuts";
import * as Tooltip from "@radix-ui/react-tooltip";
import { Loader2 } from "lucide-react";
import { useEffect, useRef, type PointerEvent } from "react";
import { toast, Toaster } from "sonner";
import { getBackend, isTauri } from "./backend";
import { Arrange } from "./components/arrange/Arrange";
import { AutomixDialog } from "./components/arrange/AutomixDialog";
import { Deck, DeckStrip } from "./components/deck/Deck";
import { WaveStack, WAVES_MIN_PX } from "./components/deck/WaveStack";
import { refreshCare, refreshRows, refreshSessions, refreshStats, refreshTags } from "./components/library/data";
import { Library } from "./components/library/Library";
import { GuidePanel } from "./components/guide/GuidePanel";
import { Crossfader, FoldedMixer, Mixer } from "./components/mixer/Mixer";
import { StudioPanel } from "./components/studio/StudioPanel";
import { CommandPalette } from "./components/shell/CommandPalette";
import { DialogHost } from "./components/shell/Dialogs";
import { SmartPlaylistHost } from "./components/library/SmartPlaylistDialog";
import { BuildSetHost } from "./components/library/BuildSetDialog";
import { MakeTrackHost } from "./components/library/MakeTrackDialog";
import { TidyHost } from "./components/library/TidyDialog";
import { SettingsDialog } from "./components/shell/SettingsDialog";
import { LearnBar } from "./components/shell/LearnBar";
import { installControllers } from "./lib/controllers";
import { TrackEditor } from "./components/editor/TrackEditor";
import { SoundEditor } from "./components/editor/SoundEditor";
import { MixReportDialog } from "./components/feedback/MixReport";
import { Tour } from "./components/guide/Tour";
import { maybeWelcome } from "./guide/tour";
import { DragLayer } from "./components/ui/DragLayer";
import { refreshMic, syncMic } from "./store/mic";
import { TopBar } from "./components/shell/TopBar";
import { ToolPanel } from "./components/shell/ToolPanel";
import { handleShortcut, openCapturedMix, runApp, toggleRecording } from "./lib/appCommands";
import { PART_NAMES, isMainWindow, refreshScreens, thisPart, thisWin, useScreens, watchScreens, type Part } from "./lib/screens";
import { LayoutWindow } from "./components/layout/LayoutWindow";
import { builtInLayout } from "./lib/layoutCommands";
import type { BuiltIn } from "./lib/layout/presets";
import { startWindowSync, syncHooks } from "./lib/windowSync";
import { MoveToScreen } from "./components/shell/MoveToScreen";
import { pushEngineState } from "./lib/engineSync";
import { installKeyboard, menuKeys } from "./lib/keyboard";
import { installMacMenu, MENU_ONLY } from "./lib/macMenu";
import { platform } from "./lib/platform";
import { useTheme } from "./lib/theme";
import { showDeckInFull, useApp } from "./store/app";
import { useLibrary } from "./store/library";
import { useTelemetry } from "./store/telemetry";
import { layoutDo, useLayout } from "./store/layout";
import { partState, startLayoutShare } from "./store/layoutShare";
import { PAGE_IDS, findWin, type PageId } from "./lib/layout/model";
import { windowNumber } from "./lib/layout/windows";
import { EditLayoutButton } from "./components/layout/EditBar";

/** Another window changed what the library shows: this one reloads its list. */
function hookLibrarySync() {
  syncHooks.libraryView = () => refreshRows();
  return () => {
    syncHooks.libraryView = null;
  };
}

export function App() {
  const ready = useApp((s) => s.ready);
  const error = useApp((s) => s.error);
  const workspace = useApp((s) => s.workspace);
  const guideOpen = useApp((s) => s.guideOpen);
  const newLayout = useApp((s) => !!s.settings?.layoutEngine);
  const theme = useTheme();

  // The new layout has one window for now: the library and tools come back from other
  // screens while it is on, and go back where they were when it is turned off.
  // Not on the first run: watchScreens has just placed the parts itself.
  const layoutSeen = useRef<boolean | null>(null);
  useEffect(() => {
    if (!ready || !isMainWindow) return;
    if (layoutSeen.current !== null && layoutSeen.current !== newLayout) void refreshScreens(true).catch(() => undefined);
    layoutSeen.current = newLayout;
  }, [ready, newLayout]);

  useEffect(() => {
    let off: (() => void)[] = [];
    let cancelled = false;
    (async () => {
      try {
        const b = await getBackend();
        const info = await b.appInfo();
        if (cancelled) return;
        installRegistry(info.registry);
        useApp.getState().set({
          info,
          transitions: info.transitions,
          fxTypes: info.fxTypes,
          settings: info.settings,
          audio: info.audio,
          decks: [0, 1, 2, 3].map((i) => info.decks[i] ?? null),
          explain: info.settings.explain,
          kit: info.kit,
          pads: info.pads,
          ready: true,
        });
        // A part window on another screen shares the main window's engine and settings:
        // it must not push its own defaults over them.
        if (isMainWindow) {
          pushEngineState();
          void refreshMic()
            .then((m) => (m.status ? syncMic() : undefined))
            .catch(() => undefined);
          maybeWelcome();
          checkSoonAfterStart();
        }
        let libTimer = 0;
        off = [
          b.onTelemetry((t) => useTelemetry.getState().set(t)),
          b.onDeckLoaded((d) => useApp.getState().setDeck(d)),
          b.onDeckEnded((deck) => (!isMainWindow ? undefined : toast.message(`Deck ${String.fromCharCode(65 + deck)} reached the end`))),
          b.onJob((j) => {
            useApp.getState().setJob(j);
            updateFinished(j);
            if (j.finished) {
              if (j.error) toast.error(j.error);
              else if (j.kind === "render") toast.success("Mix rendered", { description: j.message });
              else if (j.kind === "stems" && j.message) toast.success("Stems ready", { description: j.message });
              else if (j.kind === "analyze" && j.total) toast.success(`Analysed ${j.total} tracks`);
              else if (j.kind === "import" && j.message) toast.success("Import finished", { description: j.message });
              else if (j.kind === "copy" && j.message) (j.message.includes("could not") ? toast.warning : toast.success)("Copy finished", { description: j.message });
              // A scan or import may have changed the files, and their covers with them.
              if (j.kind === "scan" || j.kind === "import") clearArtwork();
              refreshStats();
              refreshRows();
            }
          }),
          b.onLibraryChanged(() => {
            // Scans send many of these; refresh at most a few times a second.
            window.clearTimeout(libTimer);
            libTimer = window.setTimeout(() => {
              refreshStats();
              void refreshCare();
              void refreshTags();
              const src = useLibrary.getState().source.type;
              if (src !== "suggest") refreshRows();
            }, 300);
          }),
          b.onHistoryChanged(() => {
            void refreshSessions();
            if (useLibrary.getState().source.type === "history") refreshRows();
          }),
          b.onAudioStatus((a) => {
            useApp.getState().set({ audio: a });
            if (!isMainWindow) return;
            // A new device restarts the engine with default mixer and FX values.
            pushEngineState();
            void refreshMic()
              .then((m) => (m.status ? syncMic() : undefined))
              .catch(() => undefined);
            if (a.warning) toast.warning(a.warning);
          }),
          b.onError((m) => (!isMainWindow ? undefined : toast.error(m))),
          installKeyboard(handleShortcut),
          installControllers(),
          isTauri() && platform.os === "mac" && isMainWindow
            ? installMacMenu({
                registry: () => useApp.getState().registry,
                subscribe: (cb) => useApp.subscribe((s, prev) => void (s.registry !== prev.registry && cb())),
                owned: menuKeys,
                run: (id) => {
                  if (id === MENU_ONLY.updates) useApp.getState().set({ settingsOpen: true, settingsTab: "about" });
                  else if (id.startsWith("layout.preset.")) builtInLayout(id.slice(14) as BuiltIn);
                  else handleShortcut(id);
                },
              })
            : () => undefined,
          watchScreens(),
          startLayoutShare(),
          hookLibrarySync(),
          startWindowSync(isMainWindow, (id) => (id === "global.record" ? void toggleRecording() : id.startsWith("layout.preset.") ? builtInLayout(id.slice(14) as BuiltIn) : runApp(id as Exclude<typeof id, `layout.preset.${string}`>))),
        ];
      } catch (e) {
        useApp.getState().set({ error: e instanceof Error ? e.message : String(e) });
      }
    })();
    return () => {
      cancelled = true;
      off.forEach((f) => f());
    };
  }, []);

  if (error) {
    return (
      <div className="flex h-full items-center justify-center p-8">
        <div className="max-w-lg rounded-2xl border border-red-400/30 bg-red-500/10 p-6 text-sm text-red-100">
          <div className="mb-2 text-base font-semibold">MixIt could not start</div>
          <pre className="whitespace-pre-wrap font-mono text-xs">{error}</pre>
        </div>
      </div>
    );
  }
  if (!ready) {
    return (
      <div className="flex h-full items-center justify-center gap-2 text-sm text-zinc-500">
        <Loader2 size={16} className="animate-spin" /> Starting the audio engine…
      </div>
    );
  }

  if (thisPart) return <PartWindow part={thisPart} theme={theme} />;
  if (thisWin) return <LayoutPartWindow theme={theme} />;

  return (
    <Tooltip.Provider delayDuration={600} skipDelayDuration={150}>
      <div className="app-root flex h-full flex-col bg-zinc-950 text-zinc-200">
        <TopBar />
        <div className="flex min-h-0 flex-1">
          <main className="flex min-h-0 min-w-0 flex-1 flex-col gap-1.5 p-1.5">
            {newLayout ? (
              <>
                <LayoutWindow />
              </>
            ) : (
              <>
                {workspace === "mix" && <MixView />}
                {workspace === "library" && <LibraryView />}
                {workspace === "arrange" && <Arrange />}
              </>
            )}
          </main>
          {guideOpen && <GuidePanel />}
        </div>
      </div>
      <CommandPalette />
      <SettingsDialog />
      <LearnBar />
      <TrackEditor />
      <SoundEditor />
      <MixReportDialog onEdit={(p) => void openCapturedMix(p)} />
      <Tour />
      <DragLayer />
      <AutomixDialog />
      <StudioPanel />
      <DialogHost />
      <SmartPlaylistHost />
      <BuildSetHost />
      <MakeTrackHost />
      <TidyHost />
      <Toaster theme={theme === "light" ? "light" : "dark"} position="bottom-right" closeButton />
    </Tooltip.Provider>
  );
}

/** One of the new layout's windows on another screen: drawn from the main window's layout. */
function LayoutPartWindow({ theme }: { theme: string }) {
  const id = thisWin!;
  const win = useLayout((s) => (s.layout ? findWin(s.layout, id) : null));
  const known = useLayout((s) => !!s.layout);
  const pages = win ? PAGE_IDS.filter((p) => win.pages[p]) : [];
  return (
    <Tooltip.Provider delayDuration={600} skipDelayDuration={150}>
      <div className="app-root flex h-full flex-col gap-2 bg-zinc-950 p-2 text-zinc-200">
        <header className="flex h-8 shrink-0 items-center gap-2 px-1">
          <span className="wordmark text-sm font-bold tracking-tight text-zinc-100">MixIt</span>
          <span className="text-xs text-zinc-400">Window {windowNumber(id)}</span>
          {pages.length > 1 && (
            <nav className="ml-2 flex gap-0.5" aria-label="Pages in this window">
              {pages.map((p) => (
                <button key={p} type="button" aria-pressed={win?.page === p} onClick={() => layoutDo({ op: "page", win: id, page: p })} className={clsx("h-6 rounded-md px-2 text-xs font-medium", win?.page === p ? "bg-white/[0.08] text-zinc-100" : "text-zinc-400 hover:bg-white/[0.05] hover:text-zinc-200")}>
                  {PAGE_NAMES[p]}
                </button>
              ))}
            </nav>
          )}
          <span className="ml-auto" />
          {win && <EditLayoutButton />}
        </header>
        <main className="flex min-h-0 min-w-0 flex-1 flex-col">
          {win ? (
            <LayoutWindow />
          ) : (
            <div className="m-auto max-w-sm text-center text-sm text-zinc-500">{known ? "This window's parts went back to Window 1. It closes by itself." : partState.waiting ? "Waiting for the main MixIt window…" : ""}</div>
          )}
        </main>
      </div>
      <CommandPalette />
      <TrackEditor />
      <SoundEditor />
      <DialogHost />
      <DragLayer />
      <Toaster theme={theme === "light" ? "light" : "dark"} position="bottom-right" closeButton />
    </Tooltip.Provider>
  );
}

const PAGE_NAMES: Record<PageId, string> = { mix: "Mix", library: "Library", arrange: "Arrange" };

/** A part of the main screen in a window of its own, on another screen. */
function PartWindow({ part, theme }: { part: Part; theme: string }) {
  return (
    <Tooltip.Provider delayDuration={600} skipDelayDuration={150}>
      <div className="app-root flex h-full flex-col gap-2 bg-zinc-950 p-2 text-zinc-200">
        <header className="flex h-8 shrink-0 items-center gap-2 px-1">
          <span className="wordmark text-sm font-bold tracking-tight text-zinc-100">MixIt</span>
          <span className="text-xs text-zinc-400">{PART_NAMES[part]}</span>
          <span className="ml-auto" />
          <MoveToScreen part={part} />
        </header>
        <div className="flex min-h-0 flex-1 flex-col">{part === "library" ? <Library full /> : <ToolPanel detached />}</div>
      </div>
      <CommandPalette />
      <TrackEditor />
      <SoundEditor />
      <DialogHost />
      <DragLayer />
      <Toaster theme={theme === "light" ? "light" : "dark"} position="bottom-right" closeButton />
    </Tooltip.Provider>
  );
}

/**
 * The Mix screen: waveforms, the decks either side of the mixer, and the library. The deck
 * row keeps one height on every window, so the waveforms and the library share whatever
 * height the window has (the library three parts to the waveforms' one, until someone drags
 * the handle between them).
 */
function MixView() {
  const count = useApp((s) => s.settings?.decks ?? 2);
  const decks = useShownDecks();
  const libraryHeight = useApp((s) => s.libraryHeight);
  // The library and the tools panel may be on other screens.
  const libraryAway = useScreens((s) => !!s.placement.library);
  const toolsAway = useScreens((s) => !!s.placement.tools);
  const full = useApp((s) => s.toolSize === "full") && !toolsAway;
  const four = count > 2;
  // Four decks: one deck in full on each side, the other a strip under it; a click on the
  // strip's letter swaps them, and the mixer's channel follows.
  const fullDecks = useApp((s) => s.fullDecks);
  const [left, right] = four ? fullDecks : [0, 1];
  // A DJ controller has its own mixer, so the screen's folds away and the decks get its room.
  const controller = useApp((s) => !!s.settings?.controllerConnected);
  const mixerOpen = useApp((s) => s.mixerOpen);
  const folded = controller && !mixerOpen;
  // With the tools panel on the whole screen the decks and library step aside, but the
  // waveforms of what is playing always stay in view.
  if (full) {
    return (
      <>
        <WaveStack decks={decks} fill />
        <div className="flex min-h-0 flex-[3_1_0px] gap-2">
          <ToolPanel />
        </div>
      </>
    );
  }
  const below = !(libraryAway && toolsAway);
  return (
    <>
      {/* With the library on another screen the waveforms grow and the tools take the row
          under the decks, across the whole width. */}
      <WaveStack decks={decks} fill={!below || libraryHeight != null} basis={libraryAway ? 160 : undefined} />
      <div className="flex min-h-0 shrink-0 gap-1.5">
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <Deck deck={left} />
          {four && <DeckStrip deck={stripOf(left)} onOpen={() => showDeckInFull(stripOf(left))} />}
        </div>
        {folded ? <FoldedMixer onOpen={() => useApp.getState().set({ mixerOpen: true })} /> : <Mixer count={count} shown={[left, right]} onFold={controller ? () => useApp.getState().set({ mixerOpen: false }) : undefined} />}
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <Deck deck={right} />
          {four && <DeckStrip deck={stripOf(right)} onOpen={() => showDeckInFull(stripOf(right))} />}
        </div>
      </div>
      {below && (
        <>
          <Splitter />
          <div className="flex min-h-[120px] gap-2" style={libraryHeight != null ? { flex: `0 1 ${libraryHeight}px` } : libraryAway ? { flex: "1 1 196px" } : { flex: "3 1 240px" }} data-testid="library-row">
            {!libraryAway && (
              <div className="flex min-w-0 flex-1 flex-col">
                <Library movable />
              </div>
            )}
            {!toolsAway && <ToolPanel wide={libraryAway} />}
          </div>
        </>
      )}
    </>
  );
}

/** The deck that shares a side with this one: A with C, B with D. */
const stripOf = (deck: number) => (deck % 2 === 0 ? 2 - deck : 4 - deck);

/** The decks shown: A and B, and C and D once something is loaded on them. */
function useShownDecks(): number[] {
  const count = useApp((s) => s.settings?.decks ?? 2);
  const loaded = useApp((s) => s.decks.map((d) => (d ? 1 : 0)).join(""));
  return count > 2 ? [0, 1, 2, 3].filter((d) => d < 2 || loaded[d] === "1") : [0, 1];
}

/**
 * The Library screen: the list gets the room, but what is playing stays in view. The
 * waveforms at their smallest, then a slim strip per deck (play, cue, title, key, tempo,
 * time left) with the crossfader between them, so choosing the next track never hides
 * the one playing.
 */
function LibraryView() {
  const decks = useShownDecks();
  const toMix = () => useApp.getState().set({ workspace: "mix" });
  const left = decks.filter((d) => d % 2 === 0);
  const right = decks.filter((d) => d % 2 === 1);
  return (
    <>
      <WaveStack decks={decks} small />
      <div className="flex shrink-0 gap-1.5" data-testid="deck-strips">
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          {left.map((d) => (
            <DeckStrip key={d} deck={d} onOpen={toMix} />
          ))}
        </div>
        <div className="flex h-11 w-[240px] shrink-0 items-center rounded-xl border border-white/[0.06] bg-zinc-900/60 px-2">
          <Crossfader length={168} />
        </div>
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          {right.map((d) => (
            <DeckStrip key={d} deck={d} onOpen={toMix} />
          ))}
        </div>
      </div>
      <Library full />
    </>
  );
}

/**
 * The handle between the decks and the library: drag it to trade height between the
 * waveforms and the library. A double-click goes back to sharing it automatically.
 */
function Splitter() {
  const start = useRef<{ y: number; h: number; max: number } | null>(null);
  const down = (e: PointerEvent) => {
    const row = document.querySelector<HTMLElement>('[data-testid="library-row"]');
    const waves = document.querySelector<HTMLElement>("[data-waves]");
    if (!row || !waves) return;
    const h = row.getBoundingClientRect().height;
    // The waveforms never get smaller than their smallest.
    const min = parseFloat(getComputedStyle(waves).minHeight) || WAVES_MIN_PX;
    start.current = { y: e.clientY, h, max: h + waves.getBoundingClientRect().height - min };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  };
  const move = (e: PointerEvent) => {
    const s = start.current;
    if (!s) return;
    const h = Math.max(120, Math.min(s.max, s.h - (e.clientY - s.y)));
    useApp.getState().set({ libraryHeight: Math.round(h) });
  };
  return (
    <div
      className="group -my-1 flex h-2 shrink-0 cursor-row-resize items-center justify-center"
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={() => (start.current = null)}
      onDoubleClick={() => useApp.getState().set({ libraryHeight: null })}
      title="Drag to give the waveforms or the library more room. Double-click to share it again."
    >
      <div className="h-0.5 w-12 rounded-full bg-white/10 group-hover:bg-white/30" />
    </div>
  );
}
