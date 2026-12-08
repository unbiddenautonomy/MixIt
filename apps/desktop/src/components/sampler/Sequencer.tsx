// The step sequencer: one row of squares per pad. A lit square plays that pad on that
// step, in time with the music (the engine places every hit to the sample).
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import clsx from "clsx";
import { ChevronDown, MoreHorizontal, Play, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { tap } from "../../lib/actions";
import { hex } from "../../lib/format";
import { useApp } from "../../store/app";
import {
  DRUM_KIT,
  PAGE,
  PRESETS,
  applyPreset,
  clearPattern,
  doublePattern,
  missingSounds,
  setFollow,
  setPage,
  setPitch,
  setSequencerOn,
  setStep,
  setStepBeats,
  setSteps,
  setSwing,
  shiftRow,
  useSequencer,
  type Preset,
} from "../../store/sequencer";
import { useTelemetry } from "../../store/telemetry";
import { Segmented } from "../ui/Button";
import { Knob } from "../ui/Knob";
import { loadPad } from "./SamplerPanel";
import { PadNotesDialog, notesAvailable, openPadNotes } from "./PadNotesDialog";

const STEP_OPTIONS = [8, 16, 32, 64];
const RATE_OPTIONS = [
  { value: 0.5, label: "1/8", title: "Each square is an eighth note: two per beat" },
  { value: 0.25, label: "1/16", title: "Each square is a sixteenth note: four per beat" },
  { value: 0.125, label: "1/32", title: "Each square is a thirty-second note: eight per beat, for fast rolls" },
];

const lengthText = (beats: number) => (beats >= 4 ? `${beats / 4} bar${beats > 4 ? "s" : ""}` : `${beats} beat${beats === 1 ? "" : "s"}`);

const padKits = () => useApp.getState().pads.map((p) => (p.source.type === "kit" ? p.source.id : null));

export async function loadDrumKit() {
  await Promise.all(DRUM_KIT.map((id, pad) => loadPad(pad, { type: "kit", id })));
  toast.success("A drum kit is on the pads: kick, snare, clap, hi-hats, rim, tom and shaker");
}

function startPreset(p: Preset) {
  const missing = missingSounds(p, padKits());
  const filled = applyPreset(p, padKits());
  if (missing.length > 0) {
    toast(filled ? `Some sounds of "${p.name}" are not on a pad` : `"${p.name}" needs drum sounds on the pads`, {
      description: "Load the drum kit to hear the whole pattern. It replaces the sounds on the pads.",
      action: {
        label: "Load drum kit",
        onClick: () => void loadDrumKit().then(() => applyPreset(p, padKits())),
      },
    });
  }
}

/** The grid's width that fits sixteen 24 px squares beside the pad names and row buttons. */
const SIXTEEN_PX = 64 + 16 * 24 + 15 * 2 + 3 * 3 + 28;

/** Paints squares while the pointer is held down, so a row can be filled in one drag. */
const paint = { active: false, value: true };

const pitchText = (n: number) => (n > 0 ? `+${n}` : n < 0 ? `${n}` : "");

/** A lit square in a row with pitches shows its pitch as a line, high for up and low for
 * down (a melody reads as a contour; the exact number is in the tooltip). */
function Cell({ pad, step, on, pitch, tuned, now, color, beatStart }: { pad: number; step: number; on: boolean; pitch: number; tuned: boolean; now: boolean; color: string; beatStart: boolean }) {
  return (
    <button
      type="button"
      aria-label={`Pad ${pad + 1}, step ${step + 1}${on && pitch ? `, ${pitchText(pitch)} semitones` : ""}`}
      aria-pressed={on}
      data-step={step}
      title={on ? `${pitch ? `${pitchText(pitch)} semitones. ` : ""}Scroll or press the up and down arrows to play this square higher or lower (hold Shift for a whole octave)` : undefined}
      onWheel={(e) => {
        if (!on) return;
        e.preventDefault();
        setPitch(pad, step, pitch + (e.deltaY < 0 ? 1 : -1) * (e.shiftKey ? 12 : 1));
      }}
      onPointerDown={(e) => {
        e.preventDefault();
        (e.target as HTMLElement).releasePointerCapture?.(e.pointerId);
        paint.active = true;
        paint.value = !on;
        setStep(pad, step, !on);
      }}
      onPointerEnter={() => paint.active && setStep(pad, step, paint.value)}
      onKeyDown={(e) => {
        if (e.key === " " || e.key === "Enter") {
          e.preventDefault();
          setStep(pad, step, !on);
        } else if (on && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
          e.preventDefault();
          setPitch(pad, step, pitch + (e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 12 : 1));
        }
      }}
      className={clsx("relative h-6 min-w-0 flex-1 overflow-hidden rounded-[4px] border transition-colors duration-75", beatStart && step > 0 && "ml-[3px]", now ? "border-white/70" : "border-transparent")}
      style={{ background: on ? (now ? color : `${color}cc`) : now ? "rgba(255,255,255,0.16)" : beatStart ? "rgba(255,255,255,0.09)" : "rgba(255,255,255,0.05)" }}
    >
      {on && tuned && <span className="pointer-events-none absolute inset-x-[2px] h-[2px] -translate-y-1/2 rounded-full bg-black/60" style={{ top: `${50 - (Math.max(-12, Math.min(12, pitch)) / 12) * 38}%` }} />}
    </button>
  );
}

function Row({ pad, from, count, perBeat, playing }: { pad: number; from: number; count: number; perBeat: number; playing: number }) {
  const p = useApp((s) => s.pads[pad]);
  const row = useSequencer((s) => s.pads[pad]);
  const pitches = useSequencer((s) => s.pitches[pad]);
  const tuned = useSequencer((s) => s.pitches[pad]?.some((n, i) => n !== 0 && s.pads[pad][i]) ?? false);
  const color = hex(p?.color ?? 0x64748b);
  const empty = !p || p.source.type === "empty";
  return (
    <div className={clsx("flex items-center gap-1", empty && "opacity-40")}>
      <button
        type="button"
        title={empty ? "This pad is empty: put a sound on it in the Pads tab" : `Play ${p.name}. Right-click for more`}
        onClick={() => !empty && tap(`sampler.pad.${pad + 1}`)}
        onContextMenu={(e) => {
          e.preventDefault();
          clearPattern(pad);
        }}
        className="flex h-6 w-[60px] shrink-0 items-center gap-1 truncate rounded px-1 text-left text-xs text-zinc-300 hover:bg-white/[0.06]"
      >
        <span className="size-2 shrink-0 rounded-full" style={{ background: empty ? "transparent" : color, border: empty ? "1px dashed #52525b" : undefined }} />
        <span className="truncate">{empty ? `Pad ${pad + 1}` : p.name}</span>
      </button>
      <div className="flex min-w-0 flex-1 gap-[2px]">
        {Array.from({ length: count }, (_, i) => {
          const s = from + i;
          return <Cell key={s} pad={pad} step={s} on={!!row[s]} pitch={pitches?.[s] ?? 0} tuned={tuned} now={s === playing} color={color} beatStart={perBeat > 0 && i % perBeat === 0} />;
        })}
      </div>
      <DropdownMenu.Root>
        <DropdownMenu.Trigger asChild>
          <button type="button" aria-label={`Row ${pad + 1} options`} title="Move or clear this row" className="flex size-6 shrink-0 items-center justify-center rounded-md text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100">
            <MoreHorizontal size={13} />
          </button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="end" sideOffset={4} className="menu">
            <DropdownMenu.Item className="menu-item" onSelect={() => shiftRow(pad, -1)}>
              Move the row one step earlier
            </DropdownMenu.Item>
            <DropdownMenu.Item className="menu-item" onSelect={() => shiftRow(pad, 1)}>
              Move the row one step later
            </DropdownMenu.Item>
            <DropdownMenu.Item className="menu-item" onSelect={() => clearPattern(pad)}>
              Clear the row
            </DropdownMenu.Item>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </div>
  );
}

export function Sequencer() {
  const on = useSequencer((s) => s.on);
  const steps = useSequencer((s) => s.steps);
  const stepBeats = useSequencer((s) => s.stepBeats);
  const swing = useSequencer((s) => s.swing);
  const page = useSequencer((s) => s.page);
  const follow = useSequencer((s) => s.follow);
  const padCount = useApp((s) => s.pads.length);
  const playing = useTelemetry((s) => (on ? (s.t.sequencerStep ?? -1) : -1));
  const perBeat = Math.round(1 / stepBeats);
  // Sixteen squares at a time where each can be 24 px wide, else eight.
  const grid = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(true);
  useEffect(() => {
    const el = grid.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWide(el.clientWidth >= SIXTEEN_PX));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const per = wide ? 16 : 8;
  const pages = Math.ceil(steps / per);
  const shown = Math.min(pages - 1, Math.floor((page * PAGE) / per));
  const from = shown * per;
  const count = Math.min(per, steps - from);

  // Follow the playhead across pages.
  const lastPage = useRef(shown);
  useEffect(() => {
    if (!follow || playing < 0) return;
    const p = Math.floor(playing / per);
    if (p !== lastPage.current && p < pages) {
      lastPage.current = p;
      useSequencer.setState({ page: (p * per) / PAGE });
    }
  }, [playing, follow, pages, per]);
  useEffect(() => {
    lastPage.current = shown;
  }, [shown]);

  useEffect(() => {
    const up = () => (paint.active = false);
    window.addEventListener("pointerup", up);
    return () => window.removeEventListener("pointerup", up);
  }, []);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto" data-testid="sequencer">
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          aria-label={on ? "Stop the sequencer" : "Play the sequencer"}
          title={on ? "Stop the pattern" : "Play the pattern in time with the music (or on its own at the current tempo)"}
          onClick={() => setSequencerOn(!on)}
          className={clsx("flex h-7 items-center gap-1 rounded-lg px-2 text-xs font-semibold transition-colors", on ? "bg-[var(--accent)] text-black" : "bg-white/10 text-zinc-100 hover:bg-white/15")}
        >
          {on ? <Square size={11} /> : <Play size={11} />}
          {on ? "Stop" : "Play"}
        </button>
        <Segmented value={stepBeats} onChange={setStepBeats} options={RATE_OPTIONS} />
        <div className="ml-auto flex items-center gap-1" title="Swing pushes every second square a little later, for a looser, bouncier groove">
          <Knob value={swing} min={0} max={0.5} def={0} size={24} onChange={setSwing} />
          <span className="w-[30px] text-xs tabular-nums text-zinc-400">{Math.round(swing * 200)}%</span>
        </div>
      </div>
      <div className="flex items-center gap-1.5">
        <select
          aria-label="Number of steps"
          value={steps}
          onChange={(e) => setSteps(Number(e.target.value))}
          className="h-6 shrink-0 rounded-md border border-white/10 bg-black/30 px-1 text-xs text-zinc-200"
          title={`How many squares the pattern has before it repeats (now ${lengthText(steps * stepBeats)})`}
        >
          {STEP_OPTIONS.map((n) => (
            <option key={n} value={n}>
              {n} steps
            </option>
          ))}
        </select>
        {pages > 1 && (
          <div className="flex items-center gap-0.5" role="group" aria-label="Pattern page">
            {Array.from({ length: pages }, (_, i) => (
              <button
                key={i}
                type="button"
                onClick={() => setPage((i * per) / PAGE)}
                title={`Show steps ${i * per + 1} to ${Math.min(steps, (i + 1) * per)}`}
                aria-pressed={i === shown}
                className={clsx("relative h-6 w-6 rounded-md text-xs tabular-nums", i === shown ? "bg-white/15 text-zinc-50" : "text-zinc-400 hover:text-zinc-200")}
              >
                {i + 1}
                {playing >= 0 && Math.floor(playing / per) === i && <span className="absolute bottom-0.5 left-1/2 size-1 -translate-x-1/2 rounded-full bg-[var(--accent)]" />}
              </button>
            ))}
            <label className="ml-0.5 flex items-center gap-1 text-xs text-zinc-400" title="Turn the page with the playhead">
              <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} className="accent-[var(--accent)]" />
              Follow
            </label>
          </div>
        )}
        <DropdownMenu.Root>
          <DropdownMenu.Trigger asChild>
            <button type="button" className="ml-auto flex h-6 shrink-0 items-center gap-1 whitespace-nowrap rounded-md border border-white/10 px-1.5 text-xs text-zinc-300 hover:bg-white/[0.06]">
              Patterns <ChevronDown size={11} />
            </button>
          </DropdownMenu.Trigger>
          <DropdownMenu.Portal>
            <DropdownMenu.Content align="end" sideOffset={4} className="menu max-w-[260px]">
              <DropdownMenu.Label className="px-2 py-1 text-xs uppercase tracking-wide text-zinc-500">Start from a pattern</DropdownMenu.Label>
              {PRESETS.map((p) => (
                <DropdownMenu.Item key={p.id} className="menu-item flex-col items-start" onSelect={() => startPreset(p)}>
                  <span>{p.name}</span>
                  <span className="text-xs leading-snug text-zinc-500">{p.help}</span>
                </DropdownMenu.Item>
              ))}
              <DropdownMenu.Separator className="my-1 h-px bg-white/10" />
              {notesAvailable() && (
                <DropdownMenu.Item className="menu-item flex-col items-start" onSelect={() => openPadNotes()}>
                  <span>Turn a pad's notes into a pattern…</span>
                  <span className="text-xs leading-snug text-zinc-500">Hears a riff, bassline or hummed tune and plays it back on any pad.</span>
                </DropdownMenu.Item>
              )}
              <DropdownMenu.Item className="menu-item" disabled={steps * 2 > 64} onSelect={doublePattern}>
                Double the pattern (copy it after itself)
              </DropdownMenu.Item>
              <DropdownMenu.Item className="menu-item" onSelect={() => clearPattern()}>
                Clear all squares
              </DropdownMenu.Item>
              <DropdownMenu.Item className="menu-item" onSelect={() => void loadDrumKit()}>
                Load a drum kit onto the pads
              </DropdownMenu.Item>
            </DropdownMenu.Content>
          </DropdownMenu.Portal>
        </DropdownMenu.Root>
      </div>
      <div ref={grid} className="flex flex-col gap-[3px] select-none" onPointerLeave={() => (paint.active = false)}>
        {Array.from({ length: padCount }, (_, i) => (
          <Row key={i} pad={i} from={from} count={count} perBeat={perBeat} playing={playing} />
        ))}
        <div className="flex gap-1 pl-[64px] pr-[28px]">
          <div className="flex flex-1 gap-[2px]">
            {Array.from({ length: count }, (_, i) => {
              const s = from + i;
              const beatStart = perBeat > 0 && i % perBeat === 0;
              return (
                <span key={s} className={clsx("min-w-0 flex-1 text-center text-xs tabular-nums", beatStart && i > 0 && "ml-[3px]", s === playing ? "text-[var(--accent)]" : "text-zinc-600")}>
                  {beatStart ? Math.floor((s * stepBeats) % 4) + 1 : ""}
                </span>
              );
            })}
          </div>
        </div>
      </div>
      <p className="text-xs leading-snug text-zinc-400">
        Tap squares to place a pad's sound on that step, or drag across a row. Scroll over a lit square to play it higher or lower. The pattern loops in time with the playing track, so it always lands on the beat. Click a pad name to hear it; its ⋯ button moves or clears its row.
      </p>
      <PadNotesDialog />
    </div>
  );
}
