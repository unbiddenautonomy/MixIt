// The bar shown while teaching a DJ controller: click a control on screen, then move
// the one on the controller that should drive it.
import { Gamepad2 } from "lucide-react";
import { useEffect } from "react";
import { backend } from "../../backend";
import { stopLearn, targetName, useControllers } from "../../lib/controllers";
import { Btn } from "../ui/Button";

export function LearnBar() {
  const learn = useControllers((s) => s.learn);
  const picking = learn?.phase === "pick";
  useEffect(() => {
    document.body.classList.toggle("midi-learn-pick", picking);
    return () => document.body.classList.remove("midi-learn-pick");
  }, [picking]);
  useEffect(() => {
    if (!learn) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      stopLearn();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [learn]);
  if (!learn) return null;
  const target = learn.phase === "move" ? learn.target : null;
  return (
    <div data-learn-bar data-testid="learn-bar" className="fixed left-1/2 top-3 z-[60] flex max-w-[92vw] -translate-x-1/2 items-center gap-3 rounded-xl border border-amber-400/40 bg-zinc-900/95 px-4 py-2.5 text-[13px] text-zinc-100 shadow-2xl backdrop-blur">
      <Gamepad2 size={16} className="shrink-0 text-amber-300" />
      {target ? (
        <span className="min-w-0">
          Now move the control on your controller for <b className="font-semibold">{targetName(target)}</b>.
        </span>
      ) : (
        <span className="min-w-0">Click a control on screen to teach it to your controller.</span>
      )}
      {target && (
        <Btn
          size="sm"
          tone="ghost"
          onClick={() => {
            void backend().midiLearnCancel().catch(() => undefined);
            useControllers.getState().set({ learn: { phase: "pick" } });
          }}
        >
          Pick another
        </Btn>
      )}
      <Btn size="sm" onClick={stopLearn} data-testid="learn-done">
        Done
      </Btn>
      {target && <style>{`[data-action="${CSS.escape(target)}"]{outline:2px solid #f59e0b;outline-offset:2px;border-radius:6px}`}</style>}
    </div>
  );
}
