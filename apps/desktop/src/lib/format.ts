export function clock(seconds: number, tenths = false): string {
  if (!Number.isFinite(seconds)) return "–:––";
  const neg = seconds < 0;
  let s = Math.abs(seconds);
  if (tenths) {
    const t = Math.floor(s * 10) % 10;
    s = Math.floor(s);
    return `${neg ? "-" : ""}${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}.${t}`;
  }
  s = Math.floor(s);
  const h = Math.floor(s / 3600);
  const m = Math.floor(s / 60) % 60;
  const sec = String(s % 60).padStart(2, "0");
  return `${neg ? "-" : ""}${h > 0 ? `${h}:${String(m).padStart(2, "0")}` : m}:${sec}`;
}

export function bpm(v: number | null | undefined, digits = 1): string {
  return v == null || !Number.isFinite(v) || v <= 0 ? "–" : v.toFixed(digits);
}

export function signedPct(v: number, digits = 1): string {
  const s = (v * 100).toFixed(digits);
  return v > 0 ? `+${s}%` : `${s}%`;
}

export function db(v: number, digits = 1): string {
  if (!Number.isFinite(v) || v <= -99) return "-∞";
  return `${v > 0 ? "+" : ""}${v.toFixed(digits)}`;
}

export function linToDb(x: number): number {
  return x > 1e-6 ? 20 * Math.log10(x) : -120;
}

export function hex(color: number | null | undefined, fallback = "#3b82f6"): string {
  return color == null ? fallback : `#${color.toString(16).padStart(6, "0")}`;
}

export function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

/**
 * Black or white, whichever reads better on a fill of this colour ("#rrggbb"): a hot cue
 * coloured in another DJ app can be dark, and its name and time must still read.
 */
export function inkOn(fill: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(fill.trim());
  if (!m) return "#09090b";
  const n = parseInt(m[1], 16);
  const lin = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const l = 0.2126 * lin((n >> 16) & 255) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
  // Contrast with near-black (0.0027) against contrast with near-white (0.955).
  return (l + 0.05) / 0.0527 >= 1.005 / (l + 0.05) ? "#09090b" : "#fafafa";
}

/** A colour made readable as text on the current theme (darkened on the light theme). */
export function inkColor(color: string): string {
  return `color-mix(in oklab, ${color} var(--ink), black)`;
}
