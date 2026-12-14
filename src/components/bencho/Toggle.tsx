// Bencho (https://bencho.dev/blocks/liq-toggle, MIT) — liquid toggle.
// "A switch whose droplet stretches as it slides across the track."
//
// Adapted for Playora: the original block keeps its own `on` state. The
// app's switches are controlled (SettingsSwitch takes `checked` + `onToggle`),
// so this version takes `checked` + `onChange` and the rest spring drives
// from the prop instead of internal state. The geometry, springs, drag
// handling and comments are the block's own, unchanged.
//
// The thumb is 92x46 in the block's own units; LiquidSwitch.tsx scales it
// to the 46x23 the settings rows use (the block's `local()` already divides
// pointer deltas back out of any scale, so dragging still tracks).
import "./Toggle.css";
import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { animate, motion, useMotionValue, useSpring, useTransform, useVelocity } from "framer-motion";

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/* ══ 1 · Toggle ═══════════════════════════════════════════
   Two blobs, not one. The thumb crosses at once and a smaller
   drop follows it late, so for most of the crossing the pair
   is stretched into a single waisted capsule. They must stay
   OVERLAPPED — a goo bridge across a real gap comes out thin
   and reads as two blobs and a thread. */

const TRACK = 92;
/* ── the droplet, and the air round it ─────────────────────
   36 in a 46 track, so five pixels of track show all the way
   round. It was 40 with three, which is a thumb pressed into
   its slot; five is a droplet sitting in one.

   PAD is the same five, and it has to be: the inset at the
   ends and the inset above and below are the same gap seen
   twice, and at 40/4 they were 3 and 4 — near enough to look
   like a mistake rather than a decision.

   The size is handed to the stylesheet as `--liq-thumb`
   rather than written there as well. The travel maths needs
   it and so does the circle, and two copies of a number that
   must agree is one copy too many. */
const THUMB = 36;
const PAD = (46 - THUMB) / 2;

/* the two ends of the thumb's travel, and the line between */
const SHUT_X = PAD;
const OPEN_X = TRACK - THUMB - PAD;
const MID_X = (SHUT_X + OPEN_X) / 2;

/* 23 is half of the 46px track — the pill it already is. The
   thumb stays round whatever this says: it is a droplet, and
   the whole component is about liquid. */
export function Toggle({
  checked,
  onChange,
  label,
  /* how much the droplet lengthens into its own travel,
     0..100 — the dragging ball's knob, and the same idea */
  stretch = 36,
  /* how fast it crosses, 0..100 */
  speed = 50,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  stretch?: number;
  speed?: number;
}) {
  /* held, so the settling spring knows to keep out of the way
     while a finger owns the thumb */
  const [held, setHeld] = useState(false);
  /* the pointer is over the switch. State and not `:hover`,
     because what it drives is a spring in the same transform
     the position lives in — see the note on `swell`. */
  const [hot, setHot] = useState(false);
  const rail = useRef<HTMLButtonElement | null>(null);
  const grip = useRef<{ id: number; grab: number | null; moved: boolean } | null>(null);

  /* ── ONE POSITION, WRITTEN TWO WAYS ──────────────────────
     The thumb's x is a motion value rather than a prop, which
     is what lets a finger and a spring both drive it without
     one of them having to know about the other: a drag writes
     it directly, a release animates it, and nothing re-renders
     either way. */
  const x = useMotionValue<number>(checked ? OPEN_X : SHUT_X);

  /* ── ONE BODY. STRETCH, NOT A TRAIL. ─────────────────────
     Area is kept: scaleY is 1/scaleX, so the thumb is the same
     amount of droplet whatever it is doing. */
  const vel = useVelocity(x);
  const eased = useSpring(vel, { stiffness: 380, damping: 34, mass: 0.6 });
  /* ── the divisor is the whole tuning ─────────────────────
     The thumb's peak speed on a 44px crossing is about 150px
     a second, so dividing by 1400 asked it to reach 1400 to
     mean anything: measured, the stretch peaked at 1.039 —
     arithmetically present and invisible. 600 puts the peak at
     about 1.09 at the default, which is the ball's own kind of
     give, and the cap at 0.4 leaves the top of the knob
     somewhere to go. */
  const lengthen = (v: number) =>
    1 + Math.min(0.4, Math.abs(v) / 600) * (clamp(stretch, 0, 100) / 100);

  /* ── the hover swell goes in the SAME transform ──────────
     Multiplied into scaleX and scaleY here, it is a swell
     about the droplet's own centre and the position is
     untouched. */
  const swell = useSpring(hot ? 1.035 : 1, {
    stiffness: 380,
    damping: 34,
    mass: 0.6,
  });
  const wide = useTransform([eased, swell], ([v, s]: number[]) => lengthen(v) * s);
  const tall = useTransform([eased, swell], ([v, s]: number[]) => s / lengthen(v));

  /* ── how the thumb lands when it is let go ───────────────
     Bounce is the damping and Speed is the stiffness, so both
     knobs are properties of one spring rather than of a curve.
     170/21.5 is zeta 0.87: it still arrives with a hint of give,
     and the hint is the whole of it. */
  const settle = useMemo(
    () => ({
      type: "spring" as const,
      stiffness: 170 - (50 - speed) * 1.1,
      damping: 21.5,
      mass: 0.9,
    }),
    [speed],
  );

  /* Rest is wherever `checked` says, and it is only ever applied
     when nothing is holding the thumb. The cleanup stopping
     the animation is what makes grabbing it mid-flight work. */
  useEffect(() => {
    if (held) return;
    const run = animate(x, checked ? OPEN_X : SHUT_X, settle);
    return () => run.stop();
  }, [checked, held, x, settle]);

  /* the component is drawn at whatever fraction the card
     allows, so a client delta has to be divided back out
     before it means anything in the track's own units */
  const local = (clientX: number) => {
    const el = rail.current;
    if (!el) return 0;
    const b = el.getBoundingClientRect();
    const k = b.width / (el.offsetWidth || b.width) || 1;
    return (clientX - b.left) / k;
  };

  const down = (e: React.PointerEvent) => {
    /* ── NO OFFSET YET. It is taken at the first MOVE. ──────
       Taking the offset at the first move instead means that
       move produces no displacement at all and every one after
       it tracks the delta — so a drag always starts from where
       the droplet actually is. There is no press anywhere on
       this control that can make it jump. */
    grip.current = { id: e.pointerId, grab: null, moved: false };
    setHeld(true);
    /* it throws if the id is not a live pointer — a synthetic
       event from a test or a rehearsal is exactly that — and
       the drag is perfectly usable without it, so it must not
       take the grab down with it */
    try { rail.current?.setPointerCapture(e.pointerId); } catch { /* not live */ }
  };

  const move = (e: React.PointerEvent) => {
    const g = grip.current;
    if (!g || g.id !== e.pointerId) return;
    const at = local(e.clientX);
    /* the offset, taken from where the droplet IS — see the
       note in `down`. The first move therefore asks for
       exactly the position it already has. */
    if (g.grab === null) g.grab = at - x.get();
    const next = clamp(at - g.grab, SHUT_X, OPEN_X);
    if (Math.abs(next - x.get()) > 0.4) g.moved = true;
    x.set(next);
    /* it flips as it passes the middle rather than on release,
       so the track answers under your finger */
    const past = next > MID_X;
    if (past !== checked) { onChange(past); }
  };

  const up = (e: React.PointerEvent) => {
    const g = grip.current;
    if (!g) return;
    grip.current = null;
    /* ── AND THE RELEASE IS GUARDED TOO ────────────────────
       It throws when the pointer was never captured, which the
       guard above makes possible — and unguarded it threw
       before setHeld(false), leaving the handle stuck wherever
       the drag ended. */
    try { rail.current?.releasePointerCapture?.(e.pointerId); }
    catch { /* never captured */ }
    /* A press that never travelled is a CLICK, and a click
       toggles — the switch has to keep working as a switch. */
    if (!g.moved) { onChange(!checked); }
    setHeld(false);
  };

  return (
    <button
      ref={rail}
      className="liq-sw"
      data-on={checked}
      role="switch"
      aria-checked={checked}
      aria-label={label}
      style={{ "--liq-thumb": `${THUMB}px` } as CSSProperties}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onPointerEnter={() => setHot(true)}
      onPointerLeave={() => setHot(false)}
      /* the keyboard still gets a plain switch */
      onKeyDown={(e) => {
        if (e.key !== " " && e.key !== "Enter") return;
        e.preventDefault();
        onChange(!checked);
      }}
    >
      <span className="liq-sw-blobs" aria-hidden="true">
        <motion.span className="liq-thumb" style={{ x, scaleX: wide, scaleY: tall }} />
      </span>
    </button>
  );
}
