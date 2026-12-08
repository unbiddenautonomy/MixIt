// One deck, five lines and the same height on every laptop: what is loaded and how long is
// left; the whole track; Cue, Play and Sync with key lock; the pad pages; and the pads.
// The tempo fader runs down the side nearer the mixer. Pro adds one line under the pads
// (master, key shift, slip, reverse, tempo range and nudge); nothing Easy shows moves.
// With four decks, C and D are drawn as strips (`DeckStrip`) under A and B.
import clsx from "clsx";
import { ChevronDown, ChevronUp, Disc3, KeyRound, LifeBuoy, Lock, Minus, Music2, Pause, PencilLine, Play, Plus, Undo2, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { backend } from "../../backend";
import { act, choose, press, release, setOn, setValue, tap } from "../../lib/actions";
import { bpm as fmtBpm, clock, signedPct } from "../../lib/format";
import { keyColor, keyLabel, shiftedKey } from "../../lib/keys";
import { deckCount, useApp, useNotation, usePro } from "../../store/app";
import { useDeckTele, useTelemetry } from "../../store/telemetry";
import { useLibrary } from "../../store/library";
import { ActionBtn, Btn } from "../ui/Button";
import { Ctl } from "../ui/Ctl";
import { Fader } from "../ui/Fader";
import { Overview } from "./Overview";
import { BeatDots, PhraseText } from "./BeatCounter";
import { Pads } from "./Pads";
import { useDropTarget } from "../../lib/dnd";
import { DECK_COLORS } from "./useWaveform";
import { openEditor } from "../editor/TrackEditor";
import { Cover } from "../ui/Cover";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { instantDouble } from "../../lib/performance";

export const TEMPO_RANGES = [0.06, 0.08, 0.1, 0.16, 0.5, 1];
export const TEMPO_RANGE_LABELS = ["±6%", "±8%", "±10%", "±16%", "±50%", "±100%"];

export async function loadOnDeck(deck: number, trackId: number) {
  const tele = useTelemetry.getState().t.decks[deck];
  if (tele?.playing) {
    toast.warning(`Deck ${String.fromCharCode(65 + deck)} is playing. Pause it first, or load onto another deck.`);
    return;
  }
  try {
    const info = await backend().loadTrack(deck, trackId);
    useApp.getState().setDeck(info);
    useApp.getState().set({ targetDeck: deck });
    useLibrary.getState().set({ suggestFor: info.detail.track.id });
  } catch (e) {
    toast.error(e instanceof Error ? e.message : String(e));
  }
}

/** Heights of the deck's lines, in CSS pixels. */
export const DECK_LINES = { header: 40, overview: 28, transport: 44, tabs: 24, pads: 40, pro: 32 } as const;

export function Deck({ deck, compact = false }: { deck: number; compact?: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const info = useApp((s) => s.decks[deck]);
  const pro = usePro();
  const target = useApp((s) => s.targetDeck === deck);
  const drop = useDropTarget(`deck-${deck}`, { label: `Load on deck ${L}`, tracks: (ids) => loadOnDeck(deck, ids[0]) });
  const over = drop.over;
  const color = DECK_COLORS[deck];
  if (compact) return <DeckStrip deck={deck} />;

  return (
    <section
      style={{ ["--accent" as string]: color }}
      className={clsx(
        // Fills its column so both decks line up with the mixer between them.
        "@container relative flex min-w-0 flex-1 flex-col gap-[5px] rounded-xl border bg-zinc-900/60 p-2 transition-colors",
        over ? "border-[var(--accent)] bg-[var(--accent)]/5" : target ? "border-white/[0.14]" : "border-white/[0.06]",
      )}
      onPointerDown={() => useApp.getState().set({ targetDeck: deck })}
      {...drop.props}
      data-deck={L}
    >
      <Header deck={deck} />
      {info ? <Overview deck={deck} height={DECK_LINES.overview} /> : <EmptyDeck letter={L} />}
      {/* The tempo fader sits on the side nearer the mixer, so both hands work in one area. */}
      <div className={clsx("flex min-w-0 gap-2", deck % 2 === 1 && "flex-row-reverse")}>
        <div className="relative flex min-w-0 flex-1 flex-col gap-[5px]">
          <Transport deck={deck} />
          <Pads deck={deck} />
          {/* Notes that need an answer cover the pads for a moment rather than push the deck taller. */}
          <SafetyNote deck={deck} />
          <GridOffer deck={deck} />
        </div>
        <Tempo deck={deck} />
      </div>
      {pro && <ProLine deck={deck} />}
    </section>
  );
}

/**
 * A deck in one line: letter, Play, Cue, what is loaded and time left. Decks C and D take
 * this form under A and B, and the Library screen shows every deck this way.
 */
export function DeckStrip({ deck, onOpen }: { deck: number; onOpen?: () => void }) {
  const L = String.fromCharCode(65 + deck);
  const info = useApp((s) => s.decks[deck]);
  const notation = useNotation();
  const loaded = useDeckTele(deck, (d) => d.loaded);
  const playing = useDeckTele(deck, (d) => d.playing);
  const bpm = useDeckTele(deck, (d) => Math.round(d.bpm * 10) / 10);
  const keyShift = useDeckTele(deck, (d) => Math.round(d.keyShift));
  const drop = useDropTarget(`strip-${deck}`, { label: `Load on deck ${L}`, tracks: (ids) => loadOnDeck(deck, ids[0]) });
  const t = info?.detail.track;
  const key = shiftedKey(info?.detail.key ?? t?.key, keyShift);
  return (
    <section
      style={{ ["--accent" as string]: DECK_COLORS[deck] }}
      className={clsx("@container flex h-11 min-w-0 flex-1 items-center gap-2 rounded-xl border bg-zinc-900/60 px-2", drop.over ? "border-[var(--accent)] bg-[var(--accent)]/5" : "border-white/[0.06]")}
      onPointerDown={() => useApp.getState().set({ targetDeck: deck })}
      {...drop.props}
      data-deck={L}
      data-strip
    >
      <button
        type="button"
        onClick={onOpen}
        disabled={!onOpen}
        className="flex size-7 shrink-0 items-center justify-center rounded-lg text-sm font-black text-zinc-950 disabled:cursor-default"
        style={{ background: DECK_COLORS[deck] }}
        title={onOpen ? `Show deck ${L} in full` : `Deck ${L}`}
        aria-label={onOpen ? `Show deck ${L} in full` : `Deck ${L}`}
      >
        {L}
      </button>
      <Ctl id={`deck.${L}.play`}>
        <ActionBtn id={`deck.${L}.play`} tone="play" disabled={!loaded} className={clsx("w-11 !px-0", playing && "!bg-emerald-500 !text-zinc-950")} aria-label={playing ? "Pause" : "Play"}>
          {playing ? <Pause size={14} fill="currentColor" /> : <Play size={14} fill="currentColor" />}
        </ActionBtn>
      </Ctl>
      <Ctl id={`deck.${L}.cue`}>
        <ActionBtn id={`deck.${L}.cue`} tone="cue" disabled={!loaded} className="w-12 !px-0 font-bold">
          CUE
        </ActionBtn>
      </Ctl>
      <div className="min-w-0 flex-1 truncate text-sm leading-tight" title={t ? `${t.title} · ${t.artist}` : undefined}>
        {t ? (
          <>
            <span className="font-semibold text-zinc-50">{t.title || "Untitled"}</span>
            <span className="ml-1.5 text-[13px] text-zinc-400">{t.artist}</span>
          </>
        ) : (
          <span className="text-[13px] text-zinc-400">Empty: drag a track here</span>
        )}
      </div>
      {t && (
        <>
          <span className="hidden shrink-0 rounded px-1.5 font-mono text-xs font-bold leading-5 text-zinc-950 @min-[340px]:inline" style={{ background: keyColor(key) }}>
            {keyLabel(key, notation)}
          </span>
          <span className="hidden shrink-0 font-mono text-sm font-semibold tabular-nums text-zinc-100 @min-[300px]:inline">{fmtBpm(bpm)}</span>
          <TimeReadout deck={deck} size="md" />
        </>
      )}
    </section>
  );
}

/** Where a note that needs an answer sits: over the pad pages and pads, the lines a mix can spare for a moment. */
const NOTE = "absolute inset-x-0 bottom-0 z-10 flex";

/** Shown while the safety loop holds the end of the track so the music does not stop. */
function SafetyNote({ deck }: { deck: number }) {
  const on = useDeckTele(deck, (d) => !!d.safetyLoop);
  if (!on) return null;
  const L = String.fromCharCode(65 + deck);
  return (
    <div className={NOTE} style={{ height: DECK_LINES.tabs + DECK_LINES.pads + 5 }} role="status" data-testid={`safety-note-${L}`}>
      <div className="flex min-h-0 flex-1 items-center gap-2 rounded-lg border border-amber-400/40 bg-zinc-950/95 px-2 text-xs text-amber-100">
      <LifeBuoy size={14} className="shrink-0 text-amber-300" />
      <span className="min-w-0 flex-1">Looping the last bars so the music doesn't stop. Mix in the next track, or let it end.</span>
      <button type="button" onClick={() => void tap(`deck.${L}.let_end`)} className="h-7 shrink-0 rounded-md bg-amber-300/20 px-2 font-medium text-amber-100 hover:bg-amber-300/30" data-testid={`let-end-${L}`}>
        Let it end
      </button>
      </div>
    </div>
  );
}

/** The beat helper heard this track's beats or bars somewhere else: use its grid, or keep this one. */
function GridOffer({ deck }: { deck: number }) {
  const offer = useApp((s) => s.decks[deck]?.detail.gridSuggestion ?? null);
  const [busy, setBusy] = useState(false);
  if (!offer) return null;
  const L = String.fromCharCode(65 + deck);
  const answer = async (useIt: boolean) => {
    setBusy(true);
    try {
      await backend().useGridSuggestion(deck, useIt);
      if (useIt)
        toast.success("Using the beat helper's grid", {
          description: "Undo puts MixIt's own grid back.",
          action: { label: "Undo", onClick: () => void backend().resetGrid(deck).catch((e) => toast.error(e instanceof Error ? e.message : String(e))) },
        });
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={NOTE} style={{ height: DECK_LINES.tabs + DECK_LINES.pads + 5 }} role="status" data-testid={`grid-offer-${L}`}>
      <div className="flex min-h-0 flex-1 items-center gap-2 rounded-lg border border-sky-400/40 bg-zinc-950/95 px-2 text-xs text-sky-100">
      <Disc3 size={14} className="shrink-0 text-sky-300" />
      <span className="line-clamp-3 min-w-0 flex-1">
        MixIt wasn't sure of this track's beat. A second listen hears {offer.why} ({fmtBpm(offer.bpm)} BPM, {offer.beatsPerBar} beats a bar).
      </span>
      <div className="flex shrink-0 flex-col gap-1">
      <button type="button" disabled={busy} onClick={() => void answer(true)} className="h-6 shrink-0 rounded-md bg-sky-300/20 px-2 font-medium text-sky-100 hover:bg-sky-300/30 disabled:opacity-50" data-testid={`grid-offer-use-${L}`}>
        Use it
      </button>
      <button type="button" disabled={busy} onClick={() => void answer(false)} className="h-6 shrink-0 rounded-md px-2 text-sky-100 hover:bg-white/5 disabled:opacity-50" data-testid={`grid-offer-keep-${L}`}>
        Keep this one
      </button>
      </div>
      </div>
    </div>
  );
}

function EmptyDeck({ letter }: { letter: string }) {
  return (
    <div className="flex shrink-0 items-center justify-center gap-2 truncate rounded-md border border-dashed border-white/15 px-2 text-xs text-zinc-400" style={{ height: DECK_LINES.overview }}>
      <Music2 size={14} className="shrink-0" />
      <span className="truncate">
        Drag a track here, or select one and press <kbd className="rounded border border-white/15 px-1 font-mono text-xs">Enter</kbd> for deck {letter}
      </span>
    </div>
  );
}

/**
 * The deck letter opens the deck's menu: edit the track, eject it (both also buttons on a
 * deck wide enough), or copy another deck's track here in time (an instant double).
 */
function DeckMenu({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const decks = useApp((s) => s.decks);
  const playing = useDeckTele(deck, (d) => d.playing);
  const n = deckCount();
  const others = Array.from({ length: n }, (_, i) => i).filter((i) => i !== deck && decks[i]);
  const loaded = !!decks[deck];
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button
          type="button"
          className="flex size-7 shrink-0 items-center justify-center rounded-lg text-sm font-black text-zinc-950 outline-none ring-white/60 focus-visible:ring-2"
          style={{ background: DECK_COLORS[deck] }}
          title={`Deck ${L}: edit or eject the track, or copy another deck's track here`}
          aria-label={`Deck ${L} menu`}
          data-testid={`deck-menu-${L}`}
        >
          {L}
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} className="menu">
          <DropdownMenu.Item className="menu-item" disabled={!loaded} onSelect={() => openEditor(deck)}>
            <PencilLine size={13} /> Edit track
          </DropdownMenu.Item>
          <DropdownMenu.Item className="menu-item" disabled={!loaded || playing} onSelect={() => eject(deck)}>
            <X size={13} /> Eject
          </DropdownMenu.Item>
          <DropdownMenu.Separator className="menu-sep" />
          {others.length === 0 && <div className="px-2 py-1.5 text-xs text-zinc-400">Load a track on another deck to copy it here.</div>}
          {others.map((i) => (
            <DropdownMenu.Item key={i} className="menu-item" onSelect={() => void instantDouble(i, deck)} data-testid={`double-${String.fromCharCode(65 + i)}-${L}`}>
              Copy deck {String.fromCharCode(65 + i)} here, in time
              <span className="ml-3 max-w-40 truncate text-zinc-400">{decks[i]?.detail.track.title}</span>
            </DropdownMenu.Item>
          ))}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

function eject(deck: number) {
  const L = String.fromCharCode(65 + deck);
  tap(`deck.${L}.eject`);
  useApp.setState((s) => ({ decks: s.decks.map((x, i) => (i === deck ? null : x)) }));
}

/** Line 1: letter, cover, title and artist with the key, speed and phrase under them, and time left. */
function Header({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const info = useApp((s) => s.decks[deck]);
  const notation = useNotation();
  const bpm = useDeckTele(deck, (d) => Math.round(d.bpm * 10) / 10);
  const keyShift = useDeckTele(deck, (d) => Math.round(d.keyShift));
  const keylock = useDeckTele(deck, (d) => d.keylock);
  const playing = useDeckTele(deck, (d) => d.playing);
  const t = info?.detail.track;
  const key = shiftedKey(info?.detail.key ?? t?.key, keyShift);

  return (
    <div className="flex min-w-0 shrink-0 items-center gap-2" style={{ height: DECK_LINES.header }}>
      <DeckMenu deck={deck} />
      {t && <Cover trackId={t.id} has={t.hasArt} title={t.title} artist={t.artist} size={36} rounded="rounded-md" />}
      <div className="flex min-w-0 flex-1 flex-col justify-center gap-1">
        <div className="truncate text-sm leading-tight" title={t ? `${t.title} · ${t.artist}` : undefined}>
          {t ? (
            <>
              <span className="font-semibold text-zinc-50">{t.title || "Untitled"}</span>
              <span className="ml-1.5 text-[13px] text-zinc-400">{t.artist || "Unknown artist"}</span>
            </>
          ) : (
            <span className="text-zinc-400">No track</span>
          )}
        </div>
        {t && (
          <div className="flex min-w-0 items-center gap-2 whitespace-nowrap text-xs leading-none text-zinc-400">
            <Ctl label="Key" explain={keyShift !== 0 ? `Shifted ${keyShift > 0 ? "+" : ""}${keyShift} semitones from ${keyLabel(info?.detail.key ?? t.key, notation)}.` : "The musical key. Keys next to each other on the Camelot wheel (8A, 9A, 8B) sound good together."}>
              <span className="flex shrink-0 items-center gap-1 rounded px-1 py-0.5 font-mono text-xs font-bold text-zinc-950" style={{ background: keyColor(key) }}>
                {keylock && <Lock size={10} aria-label="Key lock on" />}
                {keyLabel(key, notation)}
                {keyShift !== 0 && <span className="font-semibold opacity-80">{keyShift > 0 ? `+${keyShift}` : keyShift}</span>}
              </span>
            </Ctl>
            <span className="shrink-0">
              <span className="font-mono text-sm font-semibold tabular-nums text-zinc-100">{fmtBpm(bpm)}</span> BPM
            </span>
            <PhraseText deck={deck} />
          </div>
        )}
      </div>
      {t && (
        <div className="flex shrink-0 flex-col items-end gap-1">
          <TimeReadout deck={deck} size="lg" />
          <BeatDots deck={deck} />
        </div>
      )}
      {t && (
        // Wide decks keep Edit and Eject as buttons; on a narrow one they are first in the letter's menu.
        <div className="hidden items-center @min-[480px]:flex">
          <Ctl label="Edit track" explain="Open the track editor: fix the beat grid, name and colour cues, choose where the track starts and turn a passage into a loop or a sampler pad.">
            <Btn size="sm" tone="ghost" className="w-7 !px-0" onClick={() => openEditor(deck)} aria-label="Edit track">
              <PencilLine size={13} />
            </Btn>
          </Ctl>
          <Ctl id={`deck.${L}.eject`}>
            <Btn size="sm" tone="ghost" className="w-7 !px-0" disabled={playing} onClick={() => eject(deck)} aria-label="Eject">
              <X size={13} />
            </Btn>
          </Ctl>
        </div>
      )}
    </div>
  );
}

function TimeReadout({ deck, size }: { deck: number; size: "md" | "lg" }) {
  const [remaining, setRemaining] = useState(true);
  const pos = useDeckTele(deck, (d) => Math.floor(d.position * 10) / 10);
  const dur = useDeckTele(deck, (d) => d.duration);
  const left = Math.max(0, dur - pos);
  const warn = left < 30 && dur > 0;
  return (
    <button
      type="button"
      onClick={() => setRemaining((r) => !r)}
      title={remaining ? "Time left: click for time played" : "Time played: click for time left"}
      className={clsx("min-h-6 shrink-0 text-right font-mono font-semibold leading-none tabular-nums", size === "lg" ? "text-[22px]" : "text-base", warn ? "animate-pulse text-red-400" : "text-zinc-50")}
    >
      {remaining ? `-${clock(left)}` : clock(pos)}
    </button>
  );
}

/** Line 3: Cue, Play and Sync, with key lock and match key. */
function Transport({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const playing = useDeckTele(deck, (d) => d.playing);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  const sync = useDeckTele(deck, (d) => d.sync);
  const keylock = useDeckTele(deck, (d) => d.keylock);
  const atCue = useDeckTele(deck, (d) => Math.abs(d.position - d.cue) < 0.02);
  const big = "h-11 w-[60px] !px-0 text-sm font-bold";

  return (
    <div className="@container flex min-w-0 items-center gap-1.5" style={{ height: DECK_LINES.transport }}>
      <Ctl id={`deck.${L}.cue`}>
        <ActionBtn id={`deck.${L}.cue`} tone="cue" disabled={!loaded} className={clsx(big, atCue && !playing && "ring-1 ring-amber-400/60")}>
          CUE
        </ActionBtn>
      </Ctl>
      <Ctl id={`deck.${L}.play`}>
        <ActionBtn id={`deck.${L}.play`} tone="play" disabled={!loaded} className={clsx(big, playing && "!bg-emerald-500 !text-zinc-950 shadow-[0_0_18px_-3px_rgb(16,185,129)]")} aria-label={playing ? "Pause" : "Play"}>
          {playing ? <Pause size={18} fill="currentColor" /> : <Play size={18} fill="currentColor" />}
        </ActionBtn>
      </Ctl>
      <Ctl id={`deck.${L}.sync`}>
        <Btn active={sync} disabled={!loaded} onClick={() => setOn(`deck.${L}.sync`, !sync)} className={big}>
          SYNC
        </Btn>
      </Ctl>
      <div className="ml-auto flex items-center gap-1">
        <Ctl id={`deck.${L}.keylock`} label="Key lock" explain="Keeps the pitch steady when you change the tempo.">
          <Btn size="sm" active={keylock} onClick={() => setOn(`deck.${L}.keylock`, !keylock)} aria-label="Key lock" className="px-2">
            <Lock size={12} className="hidden @min-[400px]:block" />
            <span className="hidden @min-[330px]:inline">Key lock</span>
            <Lock size={12} className="@min-[330px]:hidden" />
          </Btn>
        </Ctl>
        <Ctl id={`deck.${L}.key_sync`} label="Match key" explain="Shifts this deck's key to fit the other deck, with key lock on.">
          <Btn size="sm" disabled={!loaded} onClick={() => tap(`deck.${L}.key_sync`)} aria-label="Match key" className="px-2">
            <KeyRound size={12} className="hidden @min-[400px]:block" />
            <span className="hidden @min-[330px]:inline">Match key</span>
            <KeyRound size={12} className="@min-[330px]:hidden" />
          </Btn>
        </Ctl>
      </div>
    </div>
  );
}

/** The tempo fader, on the deck's inner side: its change above it (click to reset), its name below. */
function Tempo({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const pro = usePro();
  const tempo = useDeckTele(deck, (d) => d.tempo);
  const change = useDeckTele(deck, (d) => Math.round(d.tempo * d.tempoRange * 1000) / 1000);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  return (
    <div className="flex w-11 shrink-0 flex-col items-center gap-[3px]">
      <Ctl id={`deck.${L}.tempo_reset`} label="Reset tempo" explain="The tempo change from the track's own speed. Click to go back to it.">
        <button
          type="button"
          disabled={!loaded || tempo === 0}
          onClick={() => (pro ? tap(`deck.${L}.tempo_reset`) : act(`deck.${L}.tempo`, { type: "value", value: 0 }))}
          className={clsx("h-6 w-11 rounded-md font-mono text-xs tabular-nums disabled:cursor-default", change === 0 ? "text-zinc-400" : "text-[var(--accent-ink)] hover:bg-white/[0.06]")}
          aria-label="Reset tempo"
        >
          {signedPct(change)}
        </button>
      </Ctl>
      <Ctl id={`deck.${L}.tempo`} side={deck % 2 === 0 ? "left" : "right"}>
        <Fader value={tempo} min={-1} max={1} def={0} length={76} onChange={(v) => setValue(`deck.${L}.tempo`, v)} label="Tempo" hideLabel />
      </Ctl>
      <span className="text-xs font-medium uppercase leading-3 tracking-wide text-zinc-400">Tempo</span>
    </div>
  );
}

/** Pro's line under the pads: master, key shift, slip and reverse; tempo range and nudge under the tempo fader. */
function ProLine({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  const master = useDeckTele(deck, (d) => d.master);
  const slip = useDeckTele(deck, (d) => d.slip);
  const reverse = useDeckTele(deck, (d) => d.reverse);
  const keyShift = useDeckTele(deck, (d) => Math.round(d.keyShift));
  const range = useDeckTele(deck, (d) => d.tempoRange);
  const rangeIndex = Math.max(0, TEMPO_RANGES.findIndex((r) => Math.abs(r - range) < 1e-3));
  const hold = (id: string) => ({ onPointerDown: () => press(id), onPointerUp: () => release(id), onPointerLeave: () => release(id) });
  return (
    <div className={clsx("flex min-w-0 shrink-0 items-center gap-1", deck % 2 === 1 && "flex-row-reverse")} style={{ height: DECK_LINES.pro }} data-testid={`deck-pro-${L}`}>
      <Ctl id={`deck.${L}.master`}>
        <Btn size="sm" tone={master ? "accent" : "default"} disabled={!loaded} onClick={() => tap(`deck.${L}.master`)} className="px-2">
          <Disc3 size={12} className="hidden @min-[440px]:block" /> Master
        </Btn>
      </Ctl>
      <div className="flex h-7 items-center rounded-lg border border-white/10 bg-white/[0.04]">
        <span className="px-1.5 text-xs text-zinc-400">Key</span>
        <Ctl id={`deck.${L}.key_shift`} label="Key down" explain="Lowers the key by a semitone.">
          <button type="button" className="flex h-7 w-6 items-center justify-center text-zinc-300 hover:bg-white/[0.08] hover:text-zinc-50" onClick={() => setValue(`deck.${L}.key_shift`, Math.max(-12, keyShift - 1))} aria-label="Key down">
            <Minus size={12} />
          </button>
        </Ctl>
        <button type="button" className="h-7 w-6 text-center font-mono text-xs text-zinc-200 hover:bg-white/[0.08]" title="Back to the track's own key" onClick={() => setValue(`deck.${L}.key_shift`, 0)}>
          {keyShift > 0 ? `+${keyShift}` : keyShift}
        </button>
        <Ctl id={`deck.${L}.key_shift`} label="Key up" explain="Raises the key by a semitone.">
          <button type="button" className="flex h-7 w-6 items-center justify-center rounded-r-lg text-zinc-300 hover:bg-white/[0.08] hover:text-zinc-50" onClick={() => setValue(`deck.${L}.key_shift`, Math.min(12, keyShift + 1))} aria-label="Key up">
            <Plus size={12} />
          </button>
        </Ctl>
      </div>
      <Ctl id={`deck.${L}.slip`}>
        <Btn size="sm" active={slip} onClick={() => setOn(`deck.${L}.slip`, !slip)} className="px-2">
          Slip
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.reverse`}>
        <Btn size="sm" active={reverse} onClick={() => setOn(`deck.${L}.reverse`, !reverse)} aria-label="Reverse" className="px-2">
          <Undo2 size={12} className="hidden @min-[440px]:block" /> Reverse
        </Btn>
      </Ctl>
      <span className="flex-1" />
      <Ctl id={`deck.${L}.tempo_range`} label="Tempo range" explain="How far the tempo fader reaches either side of the track's own speed. Smaller is finer.">
        <select
          value={rangeIndex}
          onChange={(e) => choose(`deck.${L}.tempo_range`, Number(e.target.value))}
          className="h-7 w-[58px] rounded-lg border border-white/10 bg-zinc-900 px-1 font-mono text-xs text-zinc-200 outline-none"
          aria-label="Tempo range"
        >
          {TEMPO_RANGE_LABELS.map((l, i) => (
            <option key={l} value={i}>
              {l}
            </option>
          ))}
        </select>
      </Ctl>
      <div className="flex h-7 items-center rounded-lg border border-white/10 bg-white/[0.04]">
        <Ctl id={`deck.${L}.nudge_down`} label="Nudge slower" explain="Hold to slow down a little, to pull the beats back in line.">
          <button type="button" className="flex h-7 w-7 items-center justify-center rounded-l-lg text-zinc-300 hover:bg-white/[0.08]" aria-label="Nudge slower" {...hold(`deck.${L}.nudge_down`)}>
            <ChevronDown size={13} />
          </button>
        </Ctl>
        <Ctl id={`deck.${L}.nudge_up`} label="Nudge faster" explain="Hold to speed up a little, to pull the beats back in line.">
          <button type="button" className="flex h-7 w-7 items-center justify-center rounded-r-lg text-zinc-300 hover:bg-white/[0.08]" aria-label="Nudge faster" {...hold(`deck.${L}.nudge_up`)}>
            <ChevronUp size={13} />
          </button>
        </Ctl>
      </div>
    </div>
  );
}
