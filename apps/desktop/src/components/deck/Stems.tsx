// The deck's stems: split the loaded track into vocals, drums, bass and melody, then
// switch each part on and off (Pro adds a level knob for each). The engine does not
// report the levels back, so they come from the store that lib/actions.ts mirrors.
import clsx from "clsx";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { MoreHorizontal, Scissors, X } from "lucide-react";
import { toast } from "sonner";
import { backend } from "../../backend";
import { setOn, setValue } from "../../lib/actions";
import { STEM_NAMES, STEMS, useApp, usePro, type Stem } from "../../store/app";
import { useDeckTele } from "../../store/telemetry";
import { Btn } from "../ui/Button";
import { Ctl } from "../ui/Ctl";
import { Knob } from "../ui/Knob";

const EXPLAIN: Record<Stem, string> = {
  vocals: "Switch the singing and rapping on or off.",
  drums: "Switch the drums on or off.",
  bass: "Switch the bassline (and the deepest part of the kick) on or off.",
  melody: "Switch everything else on or off: chords, synths, guitars and pads.",
};

/** The deck's stems page, one 40 px row: split the track, then a switch for each part and a menu of shortcuts. */
export function Stems({ deck }: { deck: number }) {
  const L = String.fromCharCode(65 + deck);
  const trackId = useApp((s) => s.decks[deck]?.detail.track.id ?? null);
  const has = useDeckTele(deck, (d) => !!d.stems);
  const mute = useApp((s) => s.mixer.stems[deck].mute);
  const level = useApp((s) => s.mixer.stems[deck].level);
  const job = useApp((s) => s.jobs.stems);
  const pro = usePro();
  if (trackId === null) return <p className="flex min-w-0 items-center truncate text-xs text-zinc-400">Load a track, then split it into vocals, drums, bass and melody.</p>;
  const running = !!job && !job.finished;

  if (!has) {
    const split = () => backend().splitStems(trackId).catch((e) => toast.error(e instanceof Error ? e.message : String(e)));
    return (
      <div className="flex min-w-0 flex-1 items-center gap-2" data-testid={`stems-${L}`}>
        {running ? (
          <>
            <div className="min-w-0 flex-1">
              <div className="truncate text-xs text-zinc-300">{job.message || "Splitting into stems…"}</div>
              <div className="mt-1 h-1 overflow-hidden rounded-full bg-white/[0.08]">
                <div className="h-full rounded-full bg-[var(--accent)] transition-[width]" style={{ width: `${job.total ? Math.round((100 * job.done) / job.total) : 0}%` }} />
              </div>
            </div>
            <Btn size="sm" tone="ghost" onClick={() => void backend().cancelStems()} aria-label="Stop splitting">
              <X size={12} /> Stop
            </Btn>
          </>
        ) : (
          <>
            <Ctl label="Split into stems" explain="Separate this track into vocals, drums, bass and melody, so you can switch each part on and off. It takes a little while the first time and is remembered after that.">
              <Btn onClick={split} className="h-10 shrink-0" data-testid={`stems-split-${L}`}>
                <Scissors size={13} /> Split into stems
              </Btn>
            </Ctl>
            <span className="min-w-0 truncate text-xs text-zinc-400">Vocals, drums, bass and melody</span>
          </>
        )}
      </div>
    );
  }

  const only = (keep: Stem[]) => STEMS.forEach((s) => void setOn(`deck.${L}.stem.${s}.mute`, !keep.includes(s)));
  return (
    <div className="flex min-w-0 flex-1 items-center gap-1" data-testid={`stems-${L}`}>
      {STEMS.map((s, i) => (
        <div key={s} className="flex h-10 min-w-0 flex-1 items-center justify-center gap-0.5 rounded-lg border border-white/10 px-0.5">
          <Ctl id={`deck.${L}.stem.${s}.mute`} label={STEM_NAMES[s]} explain={EXPLAIN[s]}>
            <button
              type="button"
              onClick={() => setOn(`deck.${L}.stem.${s}.mute`, !mute[i])}
              className={clsx("h-8 min-w-0 truncate rounded-md px-1 text-xs font-medium transition-colors", mute[i] ? "text-zinc-400 line-through hover:text-zinc-200" : "bg-[var(--accent)]/15 text-[var(--accent-ink)]")}
              data-testid={`stem-${L}-${s}`}
              aria-pressed={!mute[i]}
            >
              {STEM_NAMES[s]}
            </button>
          </Ctl>
          {pro && (
            <Ctl id={`deck.${L}.stem.${s}`}>
              <Knob value={level[i]} min={0} max={1} def={1} size={24} label={`${STEM_NAMES[s]} level`} onChange={(v) => setValue(`deck.${L}.stem.${s}`, v)} hideLabel />
            </Ctl>
          )}
        </div>
      ))}
      <DropdownMenu.Root>
        <DropdownMenu.Trigger asChild>
          <button type="button" className="flex h-10 w-6 shrink-0 items-center justify-center rounded-lg text-zinc-300 hover:bg-white/[0.06] hover:text-zinc-50" aria-label="Stem shortcuts" title="Vocals only, no vocals, or every part">
            <MoreHorizontal size={15} />
          </button>
        </DropdownMenu.Trigger>
        <DropdownMenu.Portal>
          <DropdownMenu.Content align="end" sideOffset={4} className="menu">
            <DropdownMenu.Item className="menu-item" onSelect={() => only(["vocals"])}>
              Vocals only <span className="ml-3 text-zinc-400">an a cappella</span>
            </DropdownMenu.Item>
            <DropdownMenu.Item className="menu-item" onSelect={() => only(["drums", "bass", "melody"])}>
              No vocals <span className="ml-3 text-zinc-400">an instrumental</span>
            </DropdownMenu.Item>
            <DropdownMenu.Item className="menu-item" disabled={!mute.some(Boolean)} onSelect={() => only([...STEMS])}>
              Every part
            </DropdownMenu.Item>
          </DropdownMenu.Content>
        </DropdownMenu.Portal>
      </DropdownMenu.Root>
    </div>
  );
}
