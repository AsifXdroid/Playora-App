// Bencho (https://bencho.dev/blocks/slide-confirm, MIT) — slide to confirm.
// "Push the handle across; past the mark it takes over and finishes itself."
//
// Adapted for Playora: the original is a demo with no callback. This version
// adds `onConfirm` (fired once, at the commit), `label` / `doneLabel`
// (the original hardcodes "Slide to confirm" / "Confirmed"), `tone`
// (`danger` paints the handle red for destructive confirms, via the block's
// own --bencho-fill-on token scoped to this instance), and `width`.
// The drag physics are the block's own, unchanged. The done morph is
// Playora's own: on commit the track collapses to a circle and a tick
// draws in (the block's unfurl is gone).
import "./SlideConfirm.css";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { animate, motion, useMotionValue, useTransform } from "framer-motion";
import { ArrowRight } from "lucide-react";

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

const SPAN = 280;
const H = 56;
/* the inset the handle keeps from the track, all four sides */
const PAD = 4;
/* the handle is a circle in a 56 track, so it is sized by the
   HEIGHT and the width knob does not touch it. Widening the
   track buys travel, not a longer handle — the thing you push
   stays the thing you push. */
const GRIP = H - PAD * 2;
/* the shortest track worth drawing. Below this the centred
   label starts to sit under the resting handle, which is the
   one collision this layout has. */
const MIN = 220;
const MAX = 380;

/* a pill, and the top of the Corner knob */
const CORNER = H / 2;
const SPEED = 50;

/* ── how far the swell is, and it is TINY ──────────────────
   The dot sits four pixels inside the track, so the ring round
   it is the whole budget for a hover. 3% of 48 is 1.4, which
   is 0.7 a side and leaves 3.3 — the liquid toggle's note is
   the long version of this arithmetic. */
const SWELL = 1.03;

/* how long the finished state stands before it resets. It has
   to reset: the wall keeps one instance of a block for the
   session, so a slide that stayed confirmed would show every
   later visitor a component with nothing to do — the fault the
   Notify demo had. */
const HOLD = 1500;

export function SlideConfirm({
  /* the track's corner, px. The handle's is this less the
     inset, which is the concentric rule every nested pair on
     this bench follows. */
  corner = CORNER,
  /* how quickly it takes over once you let go, 0..100 */
  speed = SPEED,
  /* the track's length, px. Everything that reads as distance
     in this component — the mark, the label's fade, the
     arrow's — is a fraction of the travel rather than a fixed
     number of pixels, so all of it follows this. */
  width = SPAN,
  label = "Slide to confirm",
  doneLabel = "Confirmed",
  tone = "default",
  onConfirm,
}: {
  corner?: number;
  speed?: number;
  width?: number;
  label?: string;
  doneLabel?: string;
  tone?: "default" | "danger";
  onConfirm?: () => void;
} = {}) {
  const [done, setDone] = useState(false);
  const [held, setHeld] = useState(false);
  const [hot, setHot] = useState(false);
  const track = useRef<HTMLDivElement | null>(null);
  /* the live grab. A ref rather than state for the reason every
     drag on this bench uses one: it changes on every frame of a
     gesture, which is exactly the value that must not render. */
  const grip = useRef<{ id: number; grab: number | null; moved: boolean } | null>(null);
  const beat = useRef(0);

  const x = useMotionValue(0);
  /* ── where the handle planted itself ─────────────────────
     Zero always now: the done morph collapses the track
     instead of unfurling the handle, so nothing is ever
     anchored. Kept because `wide` below is derived from it. */
  const anchor = useMotionValue(0);
  /* ── the settle ──────────────────────────────────────────
     The commit ends with the track a circle and the tick drawn
     in, which reads as the animation stopping rather than as
     the thing landing. A dip of about three per cent and back
     gives it somewhere to arrive. */
  const pulse = useMotionValue(1);
  /* the arrow's own fade, so it can leave on the COMMIT rather
     than on x — see where it is read */
  const shown = useMotionValue(1);

  /* ── the width is READ EVERY RENDER, not captured ────────
     Every derived value below is built with an inline closure,
     and useTransform re-runs those during the render that
     changes them — so moving this knob re-derives the mark,
     the fade and the wash on the same frame the number
     changes. Nothing here has to be told the width moved. */
  const span = clamp(Math.round(width), MIN, MAX);
  const TRAVEL = span - PAD * 2 - GRIP;

  /* ── the track's own width, for the done morph ───────────
     At rest it is the span; on commit it animates to H, so the
     whole control collapses to a circle centred in the space
     the pill occupied. The reset animates it back to the span. */
  const trackW = useMotionValue(span);

  const r = clamp(corner, 0, CORNER);
  /* ── the handle's corner is DERIVED ──────────────────────
     `r - PAD`, floored at zero: the radius of a thing inside
     another, less the gap between them, is what keeps the two
     curves parallel. At r = 0 both are square together rather
     than a square track holding a rounded handle. */
  const gripR = Math.max(0, r - PAD);
  /* ── the end IS the commit, and there is no knob ─────────
     There was a Commit dial, 40..100, and it had no meaning to
     set: a slide-to-confirm that fires at 60% is one you can
     trigger by knocking the handle, which is the single thing
     the gesture exists to prevent. The only honest answer is
     the end of the track, so the end is what it is. */
  const mark = TRAVEL;

  /* ── SPEED, and deliberately not Bounce ──────────────────
     zeta = c / (2 * sqrt(k * m)), so c at zeta 1 is
     2 * sqrt(k * m). Written that way the knob can move the
     stiffness freely and the spring stays honest. */
  const stiff = 260 + (clamp(speed, 0, 100) / 100) * 640;
  /* the COMMIT stays exactly on critical. It has a wall at the
     far end and the settle is what gives it a landing. */
  const spring = {
    type: "spring" as const,
    stiffness: stiff,
    damping: 2 * Math.sqrt(stiff * 0.9),
    mass: 0.9,
  };
  /* ── the RETURN is not ───────────────────────────────────
     0.62 of critical, so it arrives with something left over
     rather than stopping dead. */
  const home = { ...spring, damping: 2 * Math.sqrt(stiff * 0.9) * 0.62 };

  useEffect(() => () => {
    window.clearTimeout(beat.current);
    loose.current?.();
  }, []);

  /* ── THE DRAG IS FOLLOWED ON THE WINDOW ──────────────────
     Listening on the window removes the dependency on pointer
     capture: the events reach it whatever they are retargeted
     to and whether or not the capture survived, so a release
     ANYWHERE ends the drag — which is what a slider promises:
     your finger owns the handle until you lift it, not until
     you wander off the track. */
  const loose = useRef<(() => void) | null>(null);
  /* the handlers are rebuilt every render and the listeners are
     not, so they are reached through a ref rather than captured
     — live rather than one render stale */
  const live = useRef<{
    move: (e: PointerEvent) => void;
    up: (e: PointerEvent) => void;
  }>({ move: () => {}, up: () => {} });

  const watch = () => {
    loose.current?.();
    const onMove = (e: PointerEvent) => live.current.move(e);
    const onUp = (e: PointerEvent) => { live.current.up(e); loose.current?.(); };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    loose.current = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      loose.current = null;
    };
  };

  /* ── everything else is read off x ───────────────────────
     The wash behind the handle, the label giving up its ink,
     and the arrow fading as the end approaches are three
     readings of one number rather than three things animated
     toward the same moment. */
  const seen = useTransform(x, (v) => clamp(v, 0, TRAVEL));
  const wide = useTransform([seen, anchor], ([v, a]: number[]) =>
    GRIP + clamp(a - v, 0, TRAVEL));

  /* ── the overshoot becomes a SQUASH ──────────────────────
     The return spring is under-damped now, so it wants to
     carry past zero — and it cannot: at zero the handle is
     already against the end of its track, and four pixels of
     inset is not room to bounce in. So the position clamps and
     the energy that would have carried it past turns into
     compression instead. */
  const over = useTransform(x, (v) => Math.max(0, -v));
  const squash = useTransform(over, (o) => 1 - Math.min(0.08, o / 110));
  const wash = useTransform(seen, (v) => v + GRIP);
  const say = useTransform(seen, [0, TRAVEL * 0.55], [1, 0]);
  /* ── AND IT ANSWERS THE COMMIT, not just x ───────────────
     Read off x alone the arrow would come back during the
     reset while the tick is still showing: x rides home to
     zero, so the arrow's fade — read off x — rises as the
     track widens. `shown` is switched by the commit itself,
     so the arrow stays away until the reset is under way. */
  const arrow = useTransform([seen, shown], ([v, on]: number[]) =>
    on * clamp(1 - (v - TRAVEL * 0.55) / (TRAVEL * 0.4), 0, 1));

  /* both scales ride the same product — the swell has to be
     multiplied INTO the transform rather than set as its own
     `scale` property, which applies first and would move the
     handle along the track it is sitting on. */
  const sx = useTransform(squash, (q) => q * (hot && !held && !done ? SWELL : 1));
  const sy = useTransform(squash, (q) => (1 / q) * (hot && !held && !done ? SWELL : 1));

  const local = (clientX: number) => {
    const box = track.current?.getBoundingClientRect();
    if (!box) return 0;
    /* the block is drawn at a fraction of its own size on the
       wall and larger in the overlay, so a pointer delta in
       screen pixels is not a delta in the component's own. The
       rect's width against the width it is laid out at IS that
       scale, and dividing by it puts the finger back into the
       coordinates the geometry above is written in. */
    const k = box.width / span;
    return (clientX - box.left) / (k || 1);
  };

  const finish = () => {
    if (done) return;
    setDone(true);
    /* Playora: the commit fires the action once, at the commit. */
    onConfirm?.();
    /* ── the track becomes a CIRCLE, and a tick draws in ────
       The track's width animates from the span to H, centred
       by auto margins, so the whole pill collapses into a
       circle where it stood. The wash (ink, full track width)
       covers the visible circle, the handle at the far end is
       clipped out of sight by the track's overflow, and the
       tick — slab-coloured, drawn by pathLength — lands on
       top of it. `x` is left at the mark: the label and arrow
       are already faded, and the reset sends it home. */
    animate(shown, 0, { duration: 0.16 });
    animate(trackW, H, { type: "spring", stiffness: 380, damping: 34, mass: 0.9 });
    animate(pulse, [1, 0.974, 1], {
      duration: 0.42,
      times: [0, 0.62, 1],
      ease: [0.33, 0.55, 0.2, 1],
      /* a beat behind the collapse, so it is the landing that
         dips rather than the take-off */
      delay: 0.1,
    });
    beat.current = window.setTimeout(() => {
      setDone(false);
      animate(shown, 1, { duration: 0.22, delay: 0.12 });
      /* and the reset is the track widening back to the span
         while the handle rides home: the circle opens back
         into the pill it came from. */
      animate(trackW, span, { type: "spring", stiffness: 380, damping: 34, mass: 0.9 });
      animate(x, 0, home);
    }, HOLD);
  };

  useEffect(() => {
    return () => {
      if (beat.current) window.clearTimeout(beat.current);
    };
  }, []);

  const down = (e: React.PointerEvent) => {
    if (done) return;
    e.stopPropagation();
    /* ── NO OFFSET YET, it is taken at the first MOVE ───────
       Deciding it here is what made the toggle teleport: a
       press away from the handle would set the offset to the
       handle's own middle, and the first move then jumped it
       the whole way in one frame. Taken at the first move, that
       move asks for exactly the position the handle already
       has, and every one after it is a delta. */
    grip.current = { id: e.pointerId, grab: null, moved: false };
    setHeld(true);
    /* it throws if the id is not a live pointer — a synthetic
       event from a test or a rehearsal is exactly that — and
       the drag works without it, so it must not take the grab
       down with it */
    try { track.current?.setPointerCapture(e.pointerId); } catch { /* not live */ }
    watch();
  };

  /* both handlers take the NATIVE event as well as React's,
     because the ones that matter now arrive from `window`.
     The two shapes agree on the only two fields read here. */
  const move = (e: PointerEvent | React.PointerEvent) => {
    const g = grip.current;
    if (!g || g.id !== e.pointerId) return;
    const at = local(e.clientX);
    if (g.grab === null) { g.grab = at - x.get(); return; }
    const next = clamp(at - g.grab, 0, TRAVEL);
    if (Math.abs(next - x.get()) > 0.5) g.moved = true;
    x.set(next);
  };

  const up = (e: PointerEvent | React.PointerEvent) => {
    const g = grip.current;
    if (!g) return;
    grip.current = null;
    /* ── AND THE RELEASE IS GUARDED TOO ────────────────────
       It throws when the pointer was never captured, which the
       guard above makes possible — and unguarded it threw
       before setHeld(false), leaving the handle stuck wherever
       the drag ended. */
    try { track.current?.releasePointerCapture?.(e.pointerId); } catch { /* never captured */ }
    setHeld(false);
    if (x.get() >= mark) finish();
    else {
      animate(x, 0, home);
    }
  };

  live.current = { move, up };

  return (
    <div
      className="sld"
      style={{
        width: span,
        height: H,
        ...(tone === "danger" ? { "--bencho-fill-on": "#FF3B30" } as CSSProperties : {}),
      } as CSSProperties}
    >
      <motion.div
        className="sld-track"
        ref={track}
        style={{ borderRadius: r, scale: pulse, width: trackW, marginLeft: 'auto', marginRight: 'auto' }}
        data-held={held || undefined}
        data-done={done || undefined}
        onPointerDown={down}
      >
        {/* the part already crossed. It is not a progress bar —
            it is the ground the handle has covered, which is why
            it ends AT the handle rather than under it */}
        <motion.i
          className="sld-wash"
          aria-hidden="true"
          style={{ width: wash, borderRadius: gripR }}
        />

        <motion.span className="sld-say" style={{ opacity: say }}>
          {label}
        </motion.span>

        <motion.button
          type="button"
          className="sld-grip"
          onPointerEnter={() => setHot(true)}
          onPointerLeave={() => setHot(false)}
          style={{
            x: seen,
            scaleX: sx,
            scaleY: sy,
            /* ── the handle keeps its size ───────────────────
                `wide` is read off x and the anchor, and the
                anchor now stays at zero — so the width is
                always GRIP. The morph lives on the track
                (trackW), not on the handle: a scale would have
                dragged the corner radius with it, which is the
                one thing this shape cannot afford. */
            width: wide,
            borderRadius: gripR,
          }}
          transition={{ type: "spring", stiffness: 380, damping: 34, mass: 0.7 }}
          aria-label={done ? doneLabel : label}
        >
          <motion.span
            className="sld-arrow"
            style={{ opacity: arrow }}
            aria-hidden="true"
          >
            <ArrowRight size={20} strokeWidth={2} />
          </motion.span>
        </motion.button>

        {/* the done tick: it draws itself in once the track has
            become a circle — pathLength 0 → 1, a beat behind
            the collapse, so the circle lands first. Slab
            coloured, on the ink circle the wash leaves behind. */}
        <motion.span
          className="sld-tick"
          aria-hidden="true"
          initial={false}
          animate={{ opacity: done ? 1 : 0, scale: done ? 1 : 0.5 }}
          transition={{ duration: 0.18, ease: "easeOut" }}
        >
          <svg width="26" height="26" viewBox="0 0 24 24" fill="none">
            <motion.path
              d="M4.5 12.5l5 5L19.5 7"
              stroke="currentColor"
              strokeWidth={2.5}
              strokeLinecap="round"
              strokeLinejoin="round"
              initial={false}
              animate={{ pathLength: done ? 1 : 0 }}
              transition={{ duration: 0.35, delay: done ? 0.12 : 0, ease: "easeOut" }}
            />
          </svg>
        </motion.span>
      </motion.div>
    </div>
  );
}
