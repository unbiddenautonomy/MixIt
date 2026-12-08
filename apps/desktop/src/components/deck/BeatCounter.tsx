// The beat counter on a deck: a light for each beat of the bar, which bar of the 8-bar
// phrase the music is on, and how many bars until the next part (the drop, the
// breakdown). Mixing on phrases is what makes a transition sound planned.
import clsx from "clsx";
import { phraseInfo } from "../../lib/phrase";
import { SECTION_COLORS } from "../../lib/waveform";
import { useApp } from "../../store/app";
import { useTelemetry } from "../../store/telemetry";
import { Ctl } from "../ui/Ctl";

/** Where the music is in its phrase, as primitives so a deck only redraws when the count changes. */
function usePhrase(deck: number) {
  const detail = useApp((s) => s.decks[deck]?.detail ?? null);
  const sig = useTelemetry((s) => {
    const d = s.t.decks[deck];
    if (!detail || !d?.loaded) return "";
    const p = phraseInfo(detail, d.position);
    if (!p) return "";
    return `${p.beatInBar}|${p.barInPhrase}|${p.next?.label ?? ""}|${p.next?.bars ?? 0}`;
  });
  if (!detail || !sig) return null;
  const [beat, bar, nextLabel, nextBars] = sig.split("|");
  return { beat: Number(beat), bar, beatsPerBar: Math.max(1, detail.beatsPerBar), nextLabel, left: Number(nextBars) };
}

const EXPLAIN =
  "Dance music comes in 8-bar phrases. The lights count the beats of the bar (red on the first), the number is the bar of the phrase, and after it how long until the next part. Start the next track or swap the bass on bar 1 and it sounds planned.";

/** A light for each beat of the bar, red on the first. */
export function BeatDots({ deck }: { deck: number }) {
  const p = usePhrase(deck);
  if (!p) return <span className="h-[7px]" />;
  return (
    <span className="flex gap-[3px]" aria-hidden data-testid={`beat-counter-${deck}`}>
      {Array.from({ length: Math.min(p.beatsPerBar, 7) }, (_, i) => (
        <span key={i} className={clsx("size-[7px] rounded-full", i === p.beat ? (i === 0 ? "bg-rose-400" : "bg-[var(--accent)]") : "bg-white/15")} />
      ))}
    </span>
  );
}

/** "2/8 · Build in 7 bars": the bar of the phrase and what comes next. */
export function PhraseText({ deck }: { deck: number }) {
  const p = usePhrase(deck);
  if (!p) return null;
  const soon = p.nextLabel && p.left <= 4;
  return (
    <Ctl label="Beat counter" explain={EXPLAIN}>
      <span className="flex min-w-0 items-center gap-1.5 overflow-hidden">
        <span className={clsx("shrink-0 font-mono font-semibold tabular-nums", p.bar === "1" ? "text-rose-300" : "text-zinc-200")} title="Bar of the 8-bar phrase">
          {p.bar}/8
        </span>
        {p.nextLabel ? (
          <span className={clsx("flex min-w-0 items-center gap-1 truncate", soon ? "text-zinc-100" : "text-zinc-400")}>
            <span className="size-1.5 shrink-0 rounded-full" style={{ background: SECTION_COLORS[p.nextLabel] ?? "#71717a" }} />
            <span className="truncate">
              {p.nextLabel} {p.left <= 1 ? "next bar" : `in ${p.left} bars`}
            </span>
          </span>
        ) : (
          <span className="truncate text-zinc-400">last part</span>
        )}
      </span>
    </Ctl>
  );
}
