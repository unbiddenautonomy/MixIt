// The performance pads under each deck, each page one 40 px row so the deck keeps its
// height: hot cues, loops, beat jump, the slicer, rolls, key pads, FX, the stems and (Pro)
// the beat grid tools. What a page means is in its tab's tooltip and Explain text.
import clsx from "clsx";
import { ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight, Repeat, RotateCcw } from "lucide-react";
import { backend } from "../../backend";
import type { CueDto } from "../../backend/types";
import { choose, press, release, setOn, tap } from "../../lib/actions";
import { clock, hex, inkOn } from "../../lib/format";
import { beatsIn, HOT_CUE_COLORS } from "../../lib/waveform";
import { JUMP_LABELS, KEYPAD_RANGES, LOOP_LABELS, ROLL_BEATS, SLICE_BARS, useApp, useNotation, usePro } from "../../store/app";
import { keyColor, keyDto, keyFromIndex, keyLabel, transpose } from "../../lib/keys";
import { livePosition, useDeckTele } from "../../store/telemetry";
import { ActionBtn, Btn } from "../ui/Button";
import { Ctl } from "../ui/Ctl";
import { FxStrip } from "./FxUnit";
import { Stems } from "./Stems";

type Tab = "cues" | "loop" | "jump" | "slicer" | "roll" | "keys" | "fx" | "stems" | "grid";

const TABS: { id: Tab; label: string; explain: string; pro?: boolean }[] = [
  { id: "cues", label: "Hot cues", explain: "Eight spots in the track. Click an empty pad to save where the music is; click a saved one to jump there. Right-click or Shift-click to delete." },
  { id: "loop", label: "Loop", explain: "Repeat a few beats in time with the music, to make a track last longer or to build tension." },
  { id: "jump", label: "Jump", explain: "Jump back or forward a number of beats, staying in time.", pro: true },
  { id: "slicer", label: "Slicer", explain: "The next bars cut into eight slices. Hold a pad to play that slice in time; let go and the track carries on.", pro: true },
  { id: "roll", label: "Roll", explain: "Hold a pad to stutter the beat (the numbers are beats). Short rolls build tension before a drop.", pro: true },
  { id: "keys", label: "Keys", explain: "Play a hot cue in eight keys, a semitone apart, like a keyboard.", pro: true },
  { id: "fx", label: "FX", explain: "Three effects on this deck. Switch one on, pick it, and turn its amount. Every setting is in Tools > Effects." },
  { id: "stems", label: "Stems", explain: "Split the track into vocals, drums, bass and melody, then switch each part on and off." },
  { id: "grid", label: "Grid", explain: "Fix where MixIt thinks the beats are.", pro: true },
];

/** The pad pages' tabs and the page itself: 24 px of tabs, then one 40 px row. */
export function Pads({ deck }: { deck: number }) {
  const pro = usePro();
  const tab = useApp((s) => s.padTabs[deck]) as Tab;
  const setTab = (t: Tab) => useApp.getState().set({ padTabs: useApp.getState().padTabs.map((x, i) => (i === deck ? t : x)) });
  const tabs = TABS.filter((t) => pro || !t.pro);
  const current = tabs.some((t) => t.id === tab) ? tab : "cues";
  return (
    <>
      <div className="flex h-6 min-w-0 items-center justify-between gap-px" role="tablist" aria-label={`Deck ${String.fromCharCode(65 + deck)} pad pages`}>
        {tabs.map((t) => (
          <Ctl key={t.id} label={t.label} explain={t.explain}>
            <button
              type="button"
              role="tab"
              aria-selected={current === t.id}
              onClick={() => setTab(t.id)}
              className={clsx(
                "h-6 min-w-6 shrink-0 whitespace-nowrap rounded-md text-xs font-medium transition-colors",
                pro ? "px-1" : "px-2",
                current === t.id ? "bg-white/[0.12] text-zinc-50" : "text-zinc-400 hover:text-zinc-100",
              )}
            >
              {t.label}
            </button>
          </Ctl>
        ))}
        {!pro && <span className="flex-1" />}
      </div>
      <div className="flex h-10 min-w-0 items-stretch gap-1" data-testid={`pads-${String.fromCharCode(65 + deck)}`}>
        {current === "cues" && <HotCues deck={deck} />}
        {current === "loop" && <Loops deck={deck} pro={pro} />}
        {current === "jump" && <Jump deck={deck} />}
        {current === "slicer" && <Slicer deck={deck} />}
        {current === "roll" && <Rolls deck={deck} />}
        {current === "keys" && <KeyPads deck={deck} />}
        {current === "fx" && <FxStrip unit={deck} />}
        {current === "grid" && <Grid deck={deck} />}
        {current === "stems" && <Stems deck={deck} />}
      </div>
    </>
  );
}

/** Eight pads side by side, filling the row. */
const ROW8 = "grid min-w-0 flex-1 grid-cols-8 gap-1";
/** A small choice in a pad row. */
const PICK = "h-10 shrink-0 rounded-lg border border-white/10 bg-zinc-900 px-1 font-mono text-xs text-zinc-200 outline-none focus:border-[var(--accent)]";

/** Nearest beat to `t` when quantize is on. */
export function quantized(deck: number, t: number): number {
  const { decks, mixer } = useApp.getState();
  const d = decks[deck]?.detail;
  if (!mixer.quantize || !d?.analysed) return t;
  const near = beatsIn(d, t - d.beatPeriod, t + d.beatPeriod);
  let best = t;
  let dist = Infinity;
  for (const [b] of near) {
    if (Math.abs(b - t) < dist) {
      dist = Math.abs(b - t);
      best = b;
    }
  }
  return best;
}

function HotCues({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const cues = useApp((s) => s.decks[deck]?.detail.cues);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  const bySlot: (CueDto | undefined)[] = Array.from({ length: 8 }, (_, i) => cues?.find((c) => c.role === "hot" && c.slot === i));
  return (
    <div className={ROW8}>
      {bySlot.map((c, i) => {
        const id = `deck.${L}.hotcue.${i + 1}`;
        const color = c ? hex(c.color, hex(HOT_CUE_COLORS[i])) : undefined;
        return (
          <Ctl key={i} id={id} explain={c ? "Jumps here instantly. Right-click or Shift-click to delete." : "Click to save this spot (on the beat when quantize is on)."}>
            <button
              type="button"
              disabled={!loaded}
              aria-label={c ? `Hot cue ${i + 1}${c.label ? `, ${c.label}` : ""}, at ${clock(c.seconds)}` : `Save hot cue ${i + 1}`}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                if (e.shiftKey && c) {
                  backend().deleteHotCue(deck, i);
                  return;
                }
                if (!c) {
                  backend().setHotCue(deck, i, quantized(deck, livePosition(deck)), null, HOT_CUE_COLORS[i]);
                  return;
                }
                (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
                press(id);
              }}
              onPointerUp={() => c && release(id)}
              onContextMenu={(e) => {
                e.preventDefault();
                if (c) backend().deleteHotCue(deck, i);
              }}
              className={clsx(
                "relative flex h-10 w-full min-w-0 flex-col items-center justify-center gap-0.5 overflow-hidden rounded-lg border px-0.5 transition active:scale-[0.97] disabled:opacity-40",
                // Empty pads stay in the background so the cues you have saved stand out.
                c ? "border-transparent text-zinc-950" : "border-dashed border-white/15 bg-transparent text-zinc-400 hover:border-white/30 hover:bg-white/[0.04] hover:text-zinc-100",
              )}
              style={c ? { background: color, color: inkOn(color ?? ""), boxShadow: `0 0 14px -6px ${color}` } : undefined}
            >
              <span className={clsx("max-w-full truncate font-bold leading-none", c ? "text-xs" : "text-[13px]")}>{c?.label || i + 1}</span>
              {c && (
                <span className="flex max-w-full items-center font-mono text-xs leading-none">
                  {clock(c.seconds)}
                  {c.loopSeconds ? <Repeat size={9} className="ml-0.5 shrink-0" /> : null}
                </span>
              )}
            </button>
          </Ctl>
        );
      })}
    </div>
  );
}

function Loops({ deck, pro }: { deck: number; pro: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const size = useApp((s) => s.mixer.loopSize[deck]);
  const active = useDeckTele(deck, (d) => d.looping.active);
  const beats = useDeckTele(deck, (d) => d.looping.beats);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  // Easy offers the sizes a first mix needs; Pro every one.
  const sizes = LOOP_LABELS.map((l, i) => [l, i] as const).filter(([, i]) => pro || (i >= 4 && i <= 9));
  const btn = "h-10 shrink-0 px-2";
  return (
    <div className="flex min-w-0 flex-1 items-center gap-1">
      <Ctl id={`deck.${L}.loop.auto`}>
        {/* Pro's row is full: its loop button says its name only where the deck is wide, and
            the length shows in the picker beside it. */}
        <Btn active={active} disabled={!loaded} onClick={() => setOn(`deck.${L}.loop.auto`, !active)} aria-label={pro ? "Loop" : undefined} className={clsx(btn, pro ? "min-w-9 @max-[479px]:!px-0" : "min-w-[60px]")}>
          <Repeat size={13} />
          {pro ? <span className="hidden @min-[480px]:inline">{active ? fmtBeats(beats) : "Loop"}</span> : active ? fmtBeats(beats) : "Loop"}
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.loop.halve`}>
        <Btn onClick={() => tap(`deck.${L}.loop.halve`)} className={clsx(btn, "!px-0 w-7")} aria-label="Halve the loop">
          ½
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.loop.size`} label="Loop length" explain="How many beats the loop repeats. Choosing a length starts a loop of that length.">
        <select
          value={size}
          onChange={(e) => {
            choose(`deck.${L}.loop.size`, Number(e.target.value));
            if (!active) setOn(`deck.${L}.loop.auto`, true);
          }}
          className={clsx(PICK, "w-[52px]")}
          aria-label="Loop length in beats"
        >
          {sizes.map(([label, i]) => (
            <option key={i} value={i}>
              {label}
            </option>
          ))}
        </select>
      </Ctl>
      <Ctl id={`deck.${L}.loop.double`}>
        <Btn onClick={() => tap(`deck.${L}.loop.double`)} className={clsx(btn, "!px-0 w-7")} aria-label="Double the loop">
          ×2
        </Btn>
      </Ctl>
      {pro && (
        <>
          <Ctl id={`deck.${L}.loop.in`}>
            <Btn onClick={() => tap(`deck.${L}.loop.in`)} className={clsx(btn, "!px-1.5")}>
              In
            </Btn>
          </Ctl>
          <Ctl id={`deck.${L}.loop.out`}>
            <Btn onClick={() => tap(`deck.${L}.loop.out`)} className={clsx(btn, "!px-1.5")}>
              Out
            </Btn>
          </Ctl>
          <Ctl id={`deck.${L}.loop.reloop`}>
            <Btn onClick={() => tap(`deck.${L}.loop.reloop`)} aria-label="Reloop" className={clsx(btn, "min-w-9 !px-1.5")}>
              <RotateCcw size={13} />
              <span className="hidden @min-[480px]:inline">Reloop</span>
            </Btn>
          </Ctl>
          <Ctl id={`deck.${L}.loop.roll`}>
            <ActionBtn id={`deck.${L}.loop.roll`} className={clsx(btn, "!px-1.5")}>
              Roll
            </ActionBtn>
          </Ctl>
          <Ctl id={`deck.${L}.loop.move_back`}>
            <Btn onClick={() => tap(`deck.${L}.loop.move_back`)} aria-label="Move loop back" className={clsx(btn, "w-6 !px-0")}>
              <ChevronLeft size={13} />
            </Btn>
          </Ctl>
          <Ctl id={`deck.${L}.loop.move_fwd`}>
            <Btn onClick={() => tap(`deck.${L}.loop.move_fwd`)} aria-label="Move loop forward" className={clsx(btn, "w-6 !px-0")}>
              <ChevronRight size={13} />
            </Btn>
          </Ctl>
        </>
      )}
    </div>
  );
}

function fmtBeats(b: number): string {
  if (b <= 0) return "Loop";
  if (b >= 1) return `${Math.round(b)} beat${Math.round(b) === 1 ? "" : "s"}`;
  return `1/${Math.round(1 / b)}`;
}

function Jump({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const size = useApp((s) => s.mixer.jumpSize[deck]);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  return (
    <div className="flex min-w-0 flex-1 items-center gap-1">
      <Ctl id={`deck.${L}.beatjump.back`}>
        <Btn disabled={!loaded} onClick={() => tap(`deck.${L}.beatjump.back`)} aria-label="Jump back" className="h-10 w-9 !px-0">
          <ChevronsLeft size={15} />
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.beatjump.size`} label="Jump length" explain="How many beats each jump moves." className="min-w-0 flex-1">
        <span className="grid min-w-0 flex-1 grid-cols-6 gap-1">
          {JUMP_LABELS.map((label, i) => (
            <button
              key={i}
              type="button"
              onClick={() => choose(`deck.${L}.beatjump.size`, i)}
              aria-label={`Jump ${label} beats`}
              aria-pressed={size === i}
              className={clsx("h-10 min-w-0 rounded-lg border font-mono text-xs", size === i ? "border-[var(--accent)]/70 bg-[var(--accent)]/10 text-[var(--accent-ink)]" : "border-white/10 text-zinc-300 hover:bg-white/[0.06]")}
            >
              {label}
            </button>
          ))}
        </span>
      </Ctl>
      <Ctl id={`deck.${L}.beatjump.fwd`}>
        <Btn disabled={!loaded} onClick={() => tap(`deck.${L}.beatjump.fwd`)} aria-label="Jump forward" className="h-10 w-9 !px-0">
          <ChevronsRight size={15} />
        </Btn>
      </Ctl>
    </div>
  );
}

function Grid({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const d = useApp((s) => s.decks[deck]?.detail);
  const about = d
    ? [
        d.constantGrid ? "Constant grid" : d.warps.length ? `Warped grid, ${d.warps.length} pins` : "Warped grid",
        `confidence ${Math.round(d.tempoConfidence * 100)}%`,
        d.driftMs > 0 ? `drift ${d.driftMs.toFixed(1)} ms` : "",
        d.bpmCandidates.length > 1 ? `other tempos ${d.bpmCandidates.slice(1, 3).map((b) => b.toFixed(1)).join(", ")}` : "",
        d.tuningCents !== 0 ? `tuning ${d.tuningCents > 0 ? "+" : ""}${d.tuningCents.toFixed(0)}¢` : "",
      ]
        .filter(Boolean)
        .join(", ")
    : "";
  const btn = "h-10 shrink-0 px-2";
  return (
    <div className="flex min-w-0 flex-1 items-center gap-1" title={about} data-testid={`grid-${L}`}>
      <Ctl id={`deck.${L}.grid.set_downbeat`} label="Set downbeat" explain="Moves the grid so the first beat of a bar lands where the play head is.">
        <Btn onClick={() => tap(`deck.${L}.grid.set_downbeat`)} className={btn}>
          Downbeat
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.grid.halve`} label="Half tempo" explain="Halves the tempo, for when MixIt counted twice as many beats as the music has.">
        <Btn onClick={() => tap(`deck.${L}.grid.halve`)} className={clsx(btn, "w-7 !px-0")} aria-label="Half tempo">
          ½
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.grid.double`} label="Double tempo" explain="Doubles the tempo, for when MixIt counted only every other beat.">
        <Btn onClick={() => tap(`deck.${L}.grid.double`)} className={clsx(btn, "w-7 !px-0")} aria-label="Double tempo">
          ×2
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.grid.nudge_back`} label="Grid earlier" explain="Moves the beat lines a little earlier, so they sit exactly on the kicks.">
        <Btn onClick={() => tap(`deck.${L}.grid.nudge_back`)} aria-label="Grid earlier" className={clsx(btn, "w-6 !px-0")}>
          <ChevronLeft size={13} />
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.grid.nudge_fwd`} label="Grid later" explain="Moves the beat lines a little later, so they sit exactly on the kicks.">
        <Btn onClick={() => tap(`deck.${L}.grid.nudge_fwd`)} aria-label="Grid later" className={clsx(btn, "w-6 !px-0")}>
          <ChevronRight size={13} />
        </Btn>
      </Ctl>
      <Ctl id={`deck.${L}.grid.warp`} label="Pin beat here" explain="For tracks whose tempo wanders: stop on a kick where the beat lines have drifted off and press this. The nearest line moves onto the kick and the lines before it spread out evenly to meet it.">
        <Btn onClick={() => tap(`deck.${L}.grid.warp`)} className={btn}>
          Pin beat
        </Btn>
      </Ctl>
      {d && d.warps.length > 0 && (
        <Ctl id={`deck.${L}.grid.unwarp`} label="Remove pin" explain="Takes away the pinned beat nearest the play head (the cyan diamonds on the waveform).">
          <Btn onClick={() => tap(`deck.${L}.grid.unwarp`)} className={btn}>
            Unpin
          </Btn>
        </Ctl>
      )}
      {d && <span className="min-w-0 flex-1 truncate text-right font-mono text-xs text-zinc-400">{Math.round(d.tempoConfidence * 100)}%</span>}
    </div>
  );
}

/** Which of the 8 slices the track is in now (or -1), for lighting the pad. */
function useSliceNow(deck: number, beats: number): number {
  return useDeckTele(deck, (d) => (d.loaded && d.playing ? Math.floor((((d.beat % beats) + beats) % beats) / (beats / 8)) : -1));
}

function Slicer({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const size = useApp((s) => s.mixer.sliceSize[deck] ?? 1);
  const bars = SLICE_BARS[size] ?? 2;
  const now = useSliceNow(deck, bars * 4);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  return (
    <>
      <Ctl id={`deck.${L}.slice.size`} label="Slice length" explain="How many bars the eight slices cover.">
        <select value={size} onChange={(e) => choose(`deck.${L}.slice.size`, Number(e.target.value))} className={clsx(PICK, "w-[62px]")} aria-label="Slice length">
          {SLICE_BARS.map((b, i) => (
            <option key={b} value={i}>
              {b} bar{b > 1 ? "s" : ""}
            </option>
          ))}
        </select>
      </Ctl>
      <div className={ROW8}>
        {Array.from({ length: 8 }, (_, i) => (
          <Ctl key={i} id={`deck.${L}.slice.${i + 1}`}>
            <ActionBtn id={`deck.${L}.slice.${i + 1}`} disabled={!loaded} className={clsx("h-10 w-full min-w-0 !px-0 font-mono", now === i && "!border-[var(--accent)]/70 !bg-[var(--accent)]/15")} aria-label={`Slice ${i + 1}`}>
              {i + 1}
            </ActionBtn>
          </Ctl>
        ))}
      </div>
    </>
  );
}

function Rolls({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const loaded = useDeckTele(deck, (d) => d.loaded);
  return (
    <div className={ROW8}>
      {ROLL_BEATS.map((b, i) => (
        <Ctl key={i} id={`deck.${L}.roll.${i + 1}`}>
          <ActionBtn id={`deck.${L}.roll.${i + 1}`} disabled={!loaded} className="h-10 w-full min-w-0 !px-0 font-mono" aria-label={`Roll ${fmtBeats(b)}`}>
            {b >= 1 ? b : `1/${Math.round(1 / b)}`}
          </ActionBtn>
        </Ctl>
      ))}
    </div>
  );
}

/** Key pads: play a hot cue in 8 different keys, a semitone apart, like a keyboard. */
function KeyPads({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const cue = useApp((s) => s.mixer.keypadCue[deck] ?? 0);
  const range = useApp((s) => s.mixer.keypadRange[deck] ?? 1);
  const cues = useApp((s) => s.decks[deck]?.detail.cues);
  const key = useApp((s) => s.decks[deck]?.detail.key ?? null);
  const notation = useNotation();
  const loaded = useDeckTele(deck, (d) => d.loaded);
  const shift = useDeckTele(deck, (d) => Math.round(d.keyShift));
  const base = KEYPAD_RANGES[range]?.[1] ?? -3;
  const hot = (i: number) => cues?.find((c) => c.role === "hot" && c.slot === i);
  const chosen = hot(cue);
  return (
    <>
      <Ctl id={`deck.${L}.keypad.cue`} label="Play from" explain="The hot cue the key pads play from. An empty one is saved where the track is when you first press a key pad.">
        <select value={cue} onChange={(e) => choose(`deck.${L}.keypad.cue`, Number(e.target.value))} className={clsx(PICK, "w-[54px]")} aria-label="Hot cue the key pads play from">
          {Array.from({ length: 8 }, (_, i) => (
            <option key={i} value={i}>
              Cue {i + 1}
              {hot(i) ? "" : " (empty)"}
            </option>
          ))}
        </select>
      </Ctl>
      <Ctl id={`deck.${L}.keypad.range`} label="Key range" explain="Which eight keys the pads cover.">
        <select value={range} onChange={(e) => choose(`deck.${L}.keypad.range`, Number(e.target.value))} className={clsx(PICK, "w-[54px]")} aria-label="Key range">
          {KEYPAD_RANGES.map(([name], i) => (
            <option key={name} value={i}>
              {name}
            </option>
          ))}
        </select>
      </Ctl>
      <div className={ROW8}>
        {Array.from({ length: 8 }, (_, i) => {
          const id = `deck.${L}.keypad.${i + 1}`;
          const st = base + i;
          const k = key ? keyDto(transpose(keyFromIndex(key.index), st)) : null;
          return (
            <Ctl key={i} id={id}>
              <button
                type="button"
                disabled={!loaded}
                aria-label={`Key pad ${st > 0 ? "+" : ""}${st}`}
                onPointerDown={async (e) => {
                  if (e.button !== 0) return;
                  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
                  if (!chosen) await backend().setHotCue(deck, cue, quantized(deck, livePosition(deck)), null, HOT_CUE_COLORS[cue]);
                  press(id);
                }}
                onPointerUp={() => release(id)}
                className={clsx(
                  "flex h-10 w-full min-w-0 flex-col items-center justify-center gap-0.5 rounded-lg border font-mono transition active:scale-[0.97] disabled:opacity-40",
                  shift === st ? "border-white/60 bg-white/15 text-zinc-50" : "border-white/10 bg-white/[0.03] text-zinc-200 hover:bg-white/[0.07]",
                )}
                style={k ? { borderBottomColor: keyColor(k), borderBottomWidth: 3 } : undefined}
              >
                <span className="text-xs font-bold leading-none">{st > 0 ? `+${st}` : st}</span>
                {k && <span className="max-w-full truncate text-xs leading-none opacity-80">{keyLabel(k, notation)}</span>}
              </button>
            </Ctl>
          );
        })}
      </div>
    </>
  );
}
