// The mixer between the decks: per-channel gain, three-band EQ with kills, filter,
// headphone cue, meter and fader; the crossfader; master and headphone levels; and the
// "Mix it" button that runs a whole transition in time with the music.
import clsx from "clsx";
import * as Popover from "@radix-ui/react-popover";
import { ChevronsRight, Headphones, SlidersHorizontal, SlidersVertical, Sparkles, Square } from "lucide-react";
import { useMemo, useState } from "react";
import { choose, setOn, setValue } from "../../lib/actions";
import { startTransition, cancelTransition, transitionPair, useTransition, type TransitionId } from "../../lib/transition";
import { mixItPlan, smartMix } from "../../lib/smartMix";
import { hearMix } from "../../store/rehearse";
import { toast } from "sonner";
import { useApp, usePro } from "../../store/app";
import { useDeckTele, useTelemetry } from "../../store/telemetry";
import { Btn, Segmented } from "../ui/Button";
import { Ctl } from "../ui/Ctl";
import { Fader } from "../ui/Fader";
import { Knob } from "../ui/Knob";
import { Meter } from "../ui/Meter";
import { DECK_COLORS } from "../deck/useWaveform";
import { MicStrip } from "../mic/MicPanel";
import { AutoDjStrip } from "../autodj/AutoDj";
import { useAutoDj } from "../../store/autodj";
import { MASTER_STRIP, openStudio, useStudio } from "../../store/studio";

/** Channel order on the mixer: 2 decks A B; 4 decks C A B D, like a club mixer. */
export function channelOrder(count: number): number[] {
  return count > 2 ? [2, 0, 1, 3] : [0, 1];
}

// The mixer is three lines, the same height on every laptop so the library below keeps its
// room: each deck's EQ as a block of four knobs with the volume faders and the master and
// headphone levels between them; the crossfader with a headphone cue at each end; and
// Mix it. Pro adds one line above: gain, cue mix, the studio buttons and the options.
//
// With four decks the Mix screen passes `shown`, the two decks shown in full: their
// channels take the usual places, and a fourth line holds the volume and headphone cue of
// the two decks shown as strips, level with those strips. Without it (a layout's own mixer)
// all four channels sit side by side, narrower, each cue above its fader.

/** Heights of the mixer's lines, shared with the deck so the two line up. */
export const MIXER_TOP_PX = 116;

export function Mixer({ count, shown, onFold }: { count: number; shown?: [number, number]; onFold?: () => void }) {
  const pro = usePro();
  const four = count > 2 && !shown;
  const order = shown && count > 2 ? shown : channelOrder(count);
  const strips = shown && count > 2 ? shown.map((d) => (d % 2 === 0 ? (d === 0 ? 2 : 0) : d === 1 ? 3 : 1)) : null;
  const half = order.length / 2;
  const autodj = useAutoDj((s) => s.phase !== "off");
  return (
    <section className="flex shrink-0 flex-col gap-1.5 rounded-xl border border-white/[0.06] bg-zinc-900/60 p-2" data-testid="mixer">
      {pro && <ProLine order={order} />}
      <div className="flex items-stretch gap-1" style={{ height: MIXER_TOP_PX }}>
        <MicStrip compact={four} />
        {order.slice(0, half).map((d) => (
          <Channel key={d} deck={d} pro={pro} four={four} faderSide="right" />
        ))}
        <MasterColumn />
        {order.slice(half).map((d) => (
          <Channel key={d} deck={d} pro={pro} four={four} faderSide="left" />
        ))}
      </div>
      <div className="flex h-9 items-center gap-2">
        {!four && <CueButton deck={order[0]} wide />}
        <Crossfader length={four ? 260 : count > 2 ? 160 : 176} />
        {!four && <CueButton deck={order[1]} wide />}
      </div>
      {autodj ? <AutoDjStrip /> : <MixIt count={count} onFold={onFold} />}
      {strips && <StripChannels decks={strips} />}
    </section>
  );
}

/**
 * Four decks: the volume and headphone cue of the two decks shown as strips, level with
 * the strips. Their EQ is a click away: show the deck in full and its channel follows.
 */
function StripChannels({ decks }: { decks: number[] }) {
  return (
    <div className="flex h-10 items-center gap-2 rounded-lg bg-black/20 px-1.5" data-testid="strip-channels">
      {decks.map((d, i) => (
        <StripChannel key={d} deck={d} mirror={i === 1} />
      ))}
    </div>
  );
}

function StripChannel({ deck, mirror }: { deck: number; mirror: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const fader = useApp((s) => s.mixer.channels[deck].fader);
  const color = DECK_COLORS[deck];
  return (
    <div className={clsx("flex min-w-0 flex-1 items-center gap-1.5", mirror && "flex-row-reverse")} style={{ ["--accent" as string]: color }} data-testid={`channel-${L}`}>
      <span className="flex size-6 shrink-0 items-center justify-center rounded-md text-xs font-black text-zinc-950" style={{ background: color }}>
        {L}
      </span>
      <CueButton deck={deck} />
      <Ctl id={`mixer.${L}.fader`} className="min-w-0 flex-1 justify-center">
        <Fader value={fader} min={0} max={1} def={1} orientation="horizontal" length={92} color={color} onChange={(v) => setValue(`mixer.${L}.fader`, v)} label={`Volume ${L}`} hideLabel />
      </Ctl>
    </div>
  );
}

/** What the knob bubbles say. */
const db = (v: number) => (Math.abs(v) < 0.05 ? "0 dB" : `${v > 0 ? "+" : "−"}${Math.abs(v).toFixed(1)} dB`);
const eqReadout = (v: number) => (v <= -25.9 ? "Off" : db(v));
const filterReadout = (v: number) => (Math.abs(v) < 0.005 ? "Off" : `${v < 0 ? "Cut highs" : "Cut lows"} ${Math.round(Math.abs(v) * 100)}%`);

const BAND_KILL: Record<"high" | "mid" | "low", 0 | 1 | 2> = { high: 2, mid: 1, low: 0 };

/** One channel: its EQ block and its volume fader, the fader on the side nearer the middle. */
function Channel({ deck, pro, four, faderSide }: { deck: number; pro: boolean; four: boolean; faderSide: "left" | "right" }) {
  const L = String.fromCharCode(65 + deck);
  const color = DECK_COLORS[deck];
  return (
    <div style={{ ["--accent" as string]: color }} className={clsx("flex items-stretch gap-1", faderSide === "left" && "flex-row-reverse")} data-testid={`channel-${L}`}>
      <EqBlock deck={deck} pro={pro} four={four} />
      <FaderStrip deck={deck} four={four} />
    </div>
  );
}

/** High and Mid above Low and Filter. In Pro a click on a band's name removes that band. */
function EqBlock({ deck, pro, four }: { deck: number; pro: boolean; four: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const ch = useApp((s) => s.mixer.channels[deck]);
  const color = DECK_COLORS[deck];
  const size = four ? 28 : 34;
  const band = (key: "high" | "mid" | "low", label: string) => {
    const killed = ch.kills[BAND_KILL[key]];
    return (
      <div className="flex flex-col items-center gap-[3px]">
        <Ctl id={`mixer.${L}.eq.${key}`} side="left">
          <Knob value={ch[key]} min={-26} max={6} def={0} bipolar size={size} color={color} killed={killed} onChange={(v) => setValue(`mixer.${L}.eq.${key}`, v)} label={label} readout={eqReadout} hideLabel />
        </Ctl>
        {pro ? (
          <Ctl id={`mixer.${L}.eq.kill.${key}`} label={`Remove the ${label.toLowerCase()}`} explain={`Click the name to remove the ${label.toLowerCase()} completely, and again to bring them back.`}>
            <button
              type="button"
              onClick={() => setOn(`mixer.${L}.eq.kill.${key}`, !killed)}
              className={clsx("-my-1.5 h-6 rounded px-1 text-xs font-medium uppercase leading-none tracking-wide", killed ? "text-red-300 line-through" : "text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100")}
              aria-label={`Kill ${label}`}
              aria-pressed={killed}
            >
              {label}
            </button>
          </Ctl>
        ) : (
          <span className="text-xs font-medium uppercase leading-none tracking-wide text-zinc-400">{label}</span>
        )}
      </div>
    );
  };
  return (
    <div className={clsx("grid grid-cols-2 grid-rows-2 place-items-center rounded-lg bg-black/20 py-1", four ? "w-[84px]" : "w-[100px]")}>
      {band("high", "High")}
      {band("mid", "Mid")}
      {band("low", "Low")}
      <div className="flex flex-col items-center gap-[3px]">
        <Ctl id={`mixer.${L}.filter`} side="left">
          <Knob value={ch.filter} min={-1} max={1} def={0} bipolar size={size} color="#e879f9" onChange={(v) => setValue(`mixer.${L}.filter`, v)} label="Filter" readout={filterReadout} hideLabel />
        </Ctl>
        <span className="text-xs font-medium uppercase leading-none tracking-wide text-zinc-400">Filter</span>
      </div>
    </div>
  );
}

/** The channel's level meter beside its volume fader. With four decks its cue sits on top. */
function FaderStrip({ deck, four }: { deck: number; four: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const fader = useApp((s) => s.mixer.channels[deck].fader);
  const color = DECK_COLORS[deck];
  const len = MIXER_TOP_PX - 8 - (four ? 30 : 0);
  return (
    <div className="flex w-11 shrink-0 flex-col items-center justify-end gap-1.5 rounded-lg bg-black/20 py-1">
      {four && <CueButton deck={deck} />}
      <div className="flex items-center gap-1">
        <Meter read={(t) => t.decks[deck]?.peak ?? [0, 0]} height={len - 16} width={3} />
        <Ctl id={`mixer.${L}.fader`} side="right">
          <Fader value={fader} min={0} max={1} def={1} length={len} color={color} onChange={(v) => setValue(`mixer.${L}.fader`, v)} label="Volume" hideLabel />
        </Ctl>
      </div>
    </div>
  );
}

/** A channel's headphone cue: hear it in your headphones without the audience hearing it. */
function CueButton({ deck, wide = false }: { deck: number; wide?: boolean }) {
  const L = String.fromCharCode(65 + deck);
  const on = useApp((s) => s.mixer.channels[deck].cue);
  return (
    <Ctl id={`mixer.${L}.cue`} side="top">
      <button
        type="button"
        onClick={() => setOn(`mixer.${L}.cue`, !on)}
        className={clsx(
          "flex shrink-0 items-center justify-center gap-1.5 rounded-lg border font-medium transition-colors",
          wide ? "h-8 w-[60px] text-[13px]" : "h-6 w-9 text-xs",
          on ? "border-transparent bg-amber-400 text-zinc-950" : "border-white/10 text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-50",
        )}
        aria-label={`Headphone cue ${L}`}
        aria-pressed={on}
      >
        <Headphones size={wide ? 14 : 12} />
        {wide && <span>Cue</span>}
      </button>
    </Ctl>
  );
}

/**
 * The mixer folded away while a DJ controller is connected (the controller has one): a slim
 * column the decks give back on a click, with the level of the whole mix so clipping still shows.
 */
export function FoldedMixer({ onOpen }: { onOpen: () => void }) {
  return (
    <section className="flex w-11 shrink-0 flex-col items-center gap-2 rounded-xl border border-white/[0.06] bg-zinc-900/60 py-2" data-testid="mixer-folded">
      <button type="button" onClick={onOpen} title="Show the mixer: EQ, volume, crossfader and Mix it" aria-label="Show the mixer" className="flex w-8 flex-1 flex-col items-center justify-center gap-2 rounded-lg text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-50">
        <SlidersVertical size={15} />
        <span className="text-xs font-medium [writing-mode:vertical-rl]">Mixer</span>
      </button>
      <Meter read={(t) => t.master.peak} height={60} width={4} />
    </section>
  );
}

/** The level of the whole mix and of the headphones, between the channels. */
function MasterColumn() {
  const master = useApp((s) => s.mixer.master);
  const phones = useApp((s) => s.mixer.headphones);
  return (
    <div className="flex w-16 shrink-0 flex-col items-center justify-between rounded-lg border border-white/[0.05] bg-black/30 py-1.5">
      <Ctl id="mixer.master" side="right">
        <Knob value={master} min={-40} max={6} def={0} size={34} color="var(--color-zinc-100)" onChange={(v) => setValue("mixer.master", v)} label="Master" readout={db} />
      </Ctl>
      <Ctl id="mixer.headphones" side="right">
        <Knob value={phones} min={-40} max={6} def={-6} size={34} color="#fbbf24" onChange={(v) => setValue("mixer.headphones", v)} label="Phones" readout={db} />
      </Ctl>
    </div>
  );
}

/** Pro's line above the channels: each deck's gain and studio, the cue mix, the master's studio and the options. */
function ProLine({ order }: { order: number[] }) {
  const channels = useApp((s) => s.mixer.channels);
  const cueMix = useApp((s) => s.mixer.cueMix);
  const half = order.length / 2;
  const gain = (d: number, mirror: boolean) => {
    const L = String.fromCharCode(65 + d);
    return (
      <div key={d} style={{ ["--accent" as string]: DECK_COLORS[d] }} className={clsx("flex items-center gap-1", mirror && "flex-row-reverse")}>
        <Ctl id={`mixer.${L}.trim`} side="top">
          <Knob value={channels[d].trim} min={-12} max={12} def={0} bipolar size={24} color="var(--color-zinc-400)" onChange={(v) => setValue(`mixer.${L}.trim`, v)} label={`Gain ${L}`} readout={db} hideLabel />
        </Ctl>
        <span className="text-xs font-medium uppercase leading-none tracking-wide text-zinc-400">Gain</span>
        <StudioButton strip={d} />
      </div>
    );
  };
  return (
    <div className="flex h-7 items-center gap-2">
      {order.slice(0, half).map((d) => gain(d, false))}
      <div className="mx-auto flex items-center gap-1">
        <Ctl id="mixer.cue_mix" side="top">
          <Knob value={cueMix} min={0} max={1} def={0.5} size={24} color="#fbbf24" onChange={(v) => setValue("mixer.cue_mix", v)} label="Cue mix" hideLabel />
        </Ctl>
        <span className="text-xs font-medium uppercase leading-none tracking-wide text-zinc-400">Cue mix</span>
        <StudioButton strip={MASTER_STRIP} />
        <MixerOptions count={order.length} />
      </div>
      {order.slice(half).map((d) => gain(d, true))}
    </div>
  );
}

/** Opens the studio panel (EQ, compressor, effects sends) for a channel or the master. */
function StudioButton({ strip }: { strip: number }) {
  const open = useStudio((s) => s.open === strip);
  const busy = useApp((s) => (strip === MASTER_STRIP ? s.mixer.glue > 0 : (() => {
    const c = s.mixer.channels[strip];
    return !!c && (c.punch > 0 || c.warmth > 0 || c.space > 0 || c.echo > 0 || c.duckSource > 0 || c.gate || Math.abs(c.pan) > 0.01 || Math.abs(c.width - 1) > 0.01);
  })()));
  return (
    <Ctl label="Studio" explain="Opens this channel's studio: a detailed EQ you can see, compression, warmth, reverb and echo sends, and presets like 'Clearer vocals'." side="top">
      <button
        type="button"
        onClick={() => openStudio(open ? null : strip)}
        className={clsx("relative flex size-6 items-center justify-center rounded-md border transition-colors", open ? "border-transparent bg-[var(--accent,#e4e4e7)] text-zinc-950" : "border-white/10 text-zinc-400 hover:text-zinc-100")}
        aria-label={strip === MASTER_STRIP ? "Studio for the whole mix" : `Studio ${String.fromCharCode(65 + strip)}`}
        aria-pressed={open}
      >
        <SlidersVertical size={12} />
        {busy && !open && <span className="absolute -right-0.5 -top-0.5 size-1.5 rounded-full bg-[var(--accent,#e4e4e7)]" />}
      </button>
    </Ctl>
  );
}

export function Crossfader({ length }: { length: number }) {
  const x = useApp((s) => s.mixer.crossfader);
  return (
    <div className="flex min-w-0 flex-1 items-center justify-center gap-2">
      <XfSide side={0} />
      <Ctl id="mixer.crossfader">
        <Fader value={x} min={-1} max={1} def={0} orientation="horizontal" length={length} color="var(--color-zinc-100)" onChange={(v) => setValue("mixer.crossfader", v)} label="Crossfader" hideLabel />
      </Ctl>
      <XfSide side={2} />
    </div>
  );
}

/** The decks at one end of the crossfader (A and C on the left, B and D on the right, unless
 *  the person moved them in the mixer's options), so with four decks it never reads as deck A
 *  alone. An end with no deck shows its side's name in grey. */
function XfSide({ side }: { side: 0 | 2 }) {
  const count = useApp((s) => s.settings?.decks ?? 2);
  const assign = useApp((s) => s.mixer.assign);
  const decks = assign.slice(0, count).flatMap((a, d) => (a === side ? [d] : []));
  const name = side === 0 ? "left" : "right";
  return (
    <span className="flex gap-0.5 text-[13px] font-black" title={decks.length ? `Decks on the ${name} end: ${decks.map((d) => String.fromCharCode(65 + d)).join(", ")}` : `No deck on the ${name} end`}>
      {decks.length ? (
        decks.map((d) => (
          <span key={d} style={{ color: DECK_COLORS[d] }}>
            {String.fromCharCode(65 + d)}
          </span>
        ))
      ) : (
        <span className="text-zinc-400">{side === 0 ? "A" : "B"}</span>
      )}
    </span>
  );
}

export { transitionPair } from "../../lib/transition";

const SMART_EXPLAIN =
  "Picks the transition for these two tracks the way Auto DJ does: a bass swap for two heavy tracks, a filter fade for clashing keys or a big drop in energy, an echo out across very different tempos, a long blend when everything fits. It also picks the length, shifts a clashing key, loops a short ending and waits for a sung line to finish. A message says what it chose and why.";

function MixIt({ count, onFold }: { count: number; onFold?: () => void }) {
  const transitions = useApp((s) => s.transitions);
  const running = useTransition((s) => s.running);
  const [kind, setKind] = useState<TransitionId | "smart">("smart");
  const [beats, setBeats] = useState<number | null>(null);
  const info = useMemo(() => transitions.find((t) => t.id === kind), [transitions, kind]);
  const smart = kind === "smart";
  const len = beats ?? info?.beats ?? 32;
  // Re-render on deck state so the label shows the right pair.
  const pairKey = useTelemetry((s) =>
    s.t.decks
      .slice(0, count)
      .map((d) => `${d.loaded ? 1 : 0}${d.playing ? 1 : 0}${d.master ? 1 : 0}`)
      .join(""),
  );
  const pair = useMemo(() => transitionPair(count), [pairKey, count]); // eslint-disable-line react-hooks/exhaustive-deps
  const L = (d: number) => String.fromCharCode(65 + d);

  if (running) {
    return (
      <div className="flex h-9 items-center gap-2 rounded-lg border border-[var(--accent)]/40 bg-[var(--accent)]/10 px-2" style={{ ["--accent" as string]: DECK_COLORS[running.to] }}>
        <Sparkles size={14} className="shrink-0 text-[var(--accent-ink)]" />
        <div className="min-w-0 flex-1">
          <div className="truncate text-xs font-medium text-zinc-100">
            {transitions.find((t) => t.id === running.kind)?.name ?? running.kind}: {L(running.from)} → {L(running.to)}
            <WaitBars deck={running.from} startBeat={running.startBeat} />
          </div>
          <div className="mt-1 h-1 overflow-hidden rounded-full bg-white/10">
            <div className="h-full bg-[var(--accent)] transition-[width] duration-100" style={{ width: `${Math.round(running.progress * 100)}%` }} />
          </div>
        </div>
        <Btn size="sm" tone="ghost" onClick={cancelTransition} aria-label="Stop transition">
          <Square size={12} />
        </Btn>
      </div>
    );
  }

  return (
    <div className="flex h-9 items-center gap-1.5">
      <Ctl label="Transition" explain={smart ? SMART_EXPLAIN : info?.explain} className="min-w-0 flex-1">
        <select value={kind} onChange={(e) => setKind(e.target.value as TransitionId | "smart")} className="h-8 w-full min-w-0 rounded-lg border border-white/10 bg-zinc-900 px-2 text-[13px] text-zinc-200 outline-none" data-testid="mix-kind">
          <option value="smart">Smart mix</option>
          {transitions.map((t) => (
            <option key={t.id} value={t.id}>
              {t.name}
            </option>
          ))}
        </select>
      </Ctl>
      {kind !== "cut" && !smart && (
        <select value={len} onChange={(e) => setBeats(Number(e.target.value))} className="h-8 w-14 rounded-lg border border-white/10 bg-zinc-900 px-1 font-mono text-[13px] text-zinc-300 outline-none" title="Length in beats">
          {[4, 8, 16, 32, 64].map((b) => (
            <option key={b} value={b}>
              {b}
            </option>
          ))}
        </select>
      )}
      <Ctl id="app.hear_mix" label="Hear it first" explain="Plays this mix in your headphones before you do it: a few bars before the transition, the transition just as Mix it would run it, and a few bars after, so you can check it sounds right. The audience hears nothing.">
        <Btn
          className="w-9 !px-0"
          disabled={!pair || pair[0] === pair[1]}
          onClick={() => {
            if (!pair) return;
            const m = mixItPlan(pair[0], pair[1], kind, len);
            if (!m) toast("Play the deck you are mixing out of first, with an analysed track on both decks.");
            else void hearMix("mixer", m.out, m.inc, m.plan);
          }}
          aria-label="Hear this mix first"
          data-testid="hear-mix-it"
        >
          <Headphones size={14} />
        </Btn>
      </Ctl>
      <Ctl id="app.mix_it" label="Mix it" explain="Runs the whole transition for you, on the beat: syncs the next track, starts it at the top of the next 8-bar phrase so both tracks line up, and moves the faders and EQs like a DJ would. Touch any control to take over.">
        <Btn tone="accent" className="whitespace-nowrap" style={{ ["--accent" as string]: pair ? DECK_COLORS[pair[1]] : "#a1a1aa" }} disabled={!pair} onClick={() => pair && (kind === "smart" ? (pair[0] === pair[1] ? startTransition(pair[0], pair[1], "blend", 32) : void smartMix(pair[0], pair[1])) : startTransition(pair[0], pair[1], kind, kind === "cut" ? 0 : len))} data-testid="mix-it">
          <Sparkles size={14} />
          {pair ? (pair[0] === pair[1] ? `Start ${L(pair[0])}` : `Mix ${L(pair[0])}→${L(pair[1])}`) : "Mix it"}
        </Btn>
      </Ctl>
      {onFold && (
        <button type="button" onClick={onFold} title="Fold the mixer away: your controller has one" aria-label="Fold the mixer" className="flex h-8 w-6 shrink-0 items-center justify-center rounded-lg text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-100">
          <ChevronsRight size={14} />
        </button>
      )}
    </div>
  );
}

/** Pro mixer options: curves, EQ character, headphone split and crossfader sides. */
function MixerOptions({ count }: { count: number }) {
  const m = useApp((s) => s.mixer);
  const row = (label: string, explain: string, children: React.ReactNode) => (
    <div className="flex flex-col gap-1">
      <div className="text-xs font-semibold uppercase tracking-wider text-zinc-500">{label}</div>
      {children}
      <div className="text-xs leading-snug text-zinc-500">{explain}</div>
    </div>
  );
  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button type="button" className="flex size-6 items-center justify-center rounded-md border border-white/10 text-zinc-400 hover:bg-white/10 hover:text-zinc-100" aria-label="Mixer options" title="Mixer options">
          <SlidersHorizontal size={12} />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content side="top" sideOffset={8} className="z-50 flex w-80 flex-col gap-3 rounded-xl border border-white/10 bg-zinc-900/95 p-3 text-xs shadow-2xl backdrop-blur">
          {row(
            "Crossfader curve",
            "Smooth for long blends, sharp for quick cuts and scratching.",
            <Segmented value={m.crossfaderCurve} onChange={(v) => choose("mixer.crossfader_curve", v)} options={["Smooth", "Power", "Sharp"].map((l, i) => ({ value: i, label: l }))} />,
          )}
          {row(
            "Channel faders",
            "How quickly the channel faders get loud as you raise them.",
            <Segmented value={m.faderCurve} onChange={(v) => choose("mixer.fader_curve", v)} options={["Linear", "Smooth", "Steep"].map((l, i) => ({ value: i, label: l }))} />,
          )}
          {row(
            "EQ",
            "Classic shapes the tone gently; Isolator can remove each band completely.",
            <Segmented value={m.eqMode} onChange={(v) => choose("mixer.eq_mode", v)} options={["Classic", "Isolator"].map((l, i) => ({ value: i, label: l }))} />,
          )}
          {row(
            "Crossfader sides",
            "Which side of the crossfader each channel is on. Thru ignores the crossfader.",
            <div className="flex flex-col gap-1">
              {channelOrder(count).map((d) => (
                <div key={d} className="flex items-center gap-2">
                  <span className="w-4 font-black" style={{ color: DECK_COLORS[d] }}>
                    {String.fromCharCode(65 + d)}
                  </span>
                  <Segmented value={m.assign[d]} onChange={(v) => choose(`mixer.${String.fromCharCode(65 + d)}.assign`, v)} options={["A", "Thru", "B"].map((l, i) => ({ value: i, label: l }))} />
                </div>
              ))}
            </div>,
          )}
          <label className="flex items-center gap-2 text-zinc-300">
            <input type="checkbox" checked={m.crossfaderReverse} onChange={(e) => setOn("mixer.crossfader_reverse", e.target.checked)} />
            Reverse the crossfader
          </label>
          <label className="flex items-center gap-2 text-zinc-300">
            <input type="checkbox" checked={m.splitCue} onChange={(e) => setOn("mixer.split_cue", e.target.checked)} />
            Split cue: headphone cue left, master right
          </label>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** "starts in 3 bars" while a transition waits for the top of the next phrase. */
function WaitBars({ deck, startBeat }: { deck: number; startBeat: number }) {
  const bars = useDeckTele(deck, (d) => Math.ceil((startBeat - d.beat) / 4));
  if (bars <= 0) return null;
  return <span className="ml-1.5 font-normal text-zinc-400">starts in {bars} bar{bars === 1 ? "" : "s"}</span>;
}
