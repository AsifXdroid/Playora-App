// beUI (https://beui.dev) — components/motion/button/base.tsx.
// Adapted for Playora (see notes at the top of each change):
// - `motion/react` -> `framer-motion` (already installed; no new package).
// - No `sound` prop: beUI's sound needs its own audio-context engine and
//   sound files; the button ships with sound off by default, and this app
//   wants no UI sounds. The prop is removed rather than stubbed.
// - No clsx / tailwind-merge (not installed): local ./cn.
// - Variant classes use Playora's own palette instead of the shadcn v4
//   theme tokens (bg-primary / bg-card / text-muted-foreground / border-border)
//   that only exist on Tailwind v4 + a shadcn theme. This app is Tailwind
//   v3.4 with no such tokens, so the variants map onto the classes the app
//   already uses for the same buttons:
//   primary = the white Play button, secondary = the glass pill,
//   ghost / outline = the quiet rows.
// - The ripple logic is kept verbatim (off by default).
"use client";

import {
  AnimatePresence,
  type HTMLMotionProps,
  motion,
  useReducedMotion,
} from "framer-motion";
import {
  forwardRef,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  useCallback,
  useRef,
  useState,
} from "react";
import { EASE_OUT, SPRING_PRESS } from "./ease";
import { cn } from "./cn";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "outline";
export type ButtonSize = "sm" | "md" | "lg" | "icon";

export interface ButtonProps extends Omit<
  HTMLMotionProps<"button">,
  "children"
> {
  /** Visual style: filled, card, ghost or outline. Default: "primary" */
  variant?: ButtonVariant;
  /** Height and padding; "icon" is a square icon-only button. Default: "md" */
  size?: ButtonSize;
  /** Scale while pressed. Default 0.97: subtle, so the press reads as feedback, not a squash. */
  pressScale?: number;
  /** Spawn a Material-style ripple from the press point. Off by default. */
  ripple?: boolean;
  children?: ReactNode;
}

export interface ButtonLinkProps extends Omit<
  HTMLMotionProps<"a">,
  "children"
> {
  /** Visual style: filled, card, ghost or outline. Default: "primary" */
  variant?: ButtonVariant;
  /** Height and padding; "icon" is a square icon-only link. Default: "md" */
  size?: ButtonSize;
  /** Scale while pressed. Default 0.97. */
  pressScale?: number;
  children?: ReactNode;
}

type Ripple = { id: number; x: number; y: number; size: number };

// Playora palette (Tailwind v3 — no shadcn v4 theme tokens in this app).
const VARIANT_CLASS: Record<ButtonVariant, string> = {
  primary: "bg-white text-[#08090A] hover:bg-zinc-200",
  secondary: "liquid-glass-pill text-zinc-100",
  ghost: "text-[#A0A5B0] hover:text-zinc-100 hover:bg-white/[0.06]",
  outline:
    "border border-white/[0.12] bg-transparent text-zinc-100 hover:bg-white/[0.06]",
};

const SIZE_CLASS: Record<ButtonSize, string> = {
  sm: "h-8 px-3 text-xs gap-1.5 rounded-full",
  md: "h-10 px-5 text-sm gap-2 rounded-full",
  lg: "h-12 px-6 text-base gap-2 rounded-full",
  icon: "h-8 w-8 rounded-full",
};

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(
  function Button(
    {
      variant = "primary",
      size = "md",
      pressScale = 0.97,
      ripple = false,
      className,
      children,
      onPointerDown,
      onClick,
      ...rest
    },
    ref,
  ) {
    const reduce = useReducedMotion();

    const [ripples, setRipples] = useState<Ripple[]>([]);
    const nextId = useRef(0);

    const handleClick = useCallback(
      (event: MouseEvent<HTMLButtonElement>) => {
        onClick?.(event);
      },
      [onClick],
    );

    const handlePointerDown = useCallback(
      (event: PointerEvent<HTMLButtonElement>) => {
        if (ripple && !reduce) {
          const rect = event.currentTarget.getBoundingClientRect();
          const size = Math.max(rect.width, rect.height) * 2;
          const id = nextId.current++;

          setRipples((prev) => [
            ...prev,
            {
              id,
              x: event.clientX - rect.left,
              y: event.clientY - rect.top,
              size,
            },
          ]);
        }

        onPointerDown?.(event);
      },
      [ripple, reduce, onPointerDown],
    );

    return (
      // Hover changes colour only: a hover scale blurs the label, and buttons
      // are hovered far too often for movement to earn its place.
      <motion.button
        ref={ref}
        type="button"
        whileTap={reduce ? undefined : { scale: pressScale }}
        transition={SPRING_PRESS}
        onPointerDown={handlePointerDown}
        onClick={handleClick}
        className={cn(
          "inline-flex items-center justify-center font-medium select-none",
          "transition-colors",
          "disabled:pointer-events-none disabled:opacity-50",
          ripple && "relative overflow-hidden",
          VARIANT_CLASS[variant],
          SIZE_CLASS[size],
          className,
        )}
        {...rest}
      >
        {ripple && !reduce ? (
          <span className="pointer-events-none absolute inset-0 overflow-hidden rounded-[inherit]">
            <AnimatePresence>
              {ripples.map((r) => (
                <motion.span
                  key={r.id}
                  className="absolute rounded-full bg-current"
                  style={{
                    left: r.x,
                    top: r.y,
                    width: r.size,
                    height: r.size,
                    x: "-50%",
                    y: "-50%",
                  }}
                  initial={{ scale: 0.05, opacity: 0.3 }}
                  animate={{ scale: 1, opacity: 0 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.8, ease: EASE_OUT }}
                  onAnimationComplete={() =>
                    setRipples((prev) => prev.filter((x) => x.id !== r.id))
                  }
                />
              ))}
            </AnimatePresence>
          </span>
        ) : null}

        {children}
      </motion.button>
    );
  },
);

export const ButtonLink = forwardRef<HTMLAnchorElement, ButtonLinkProps>(
  function ButtonLink(
    {
      variant = "primary",
      size = "md",
      pressScale = 0.97,
      className,
      children,
      ...rest
    },
    ref,
  ) {
    const reduce = useReducedMotion();

    return (
      <motion.a
        ref={ref}
        whileTap={reduce ? undefined : { scale: pressScale }}
        transition={SPRING_PRESS}
        className={cn(
          "inline-flex items-center justify-center font-medium select-none",
          "transition-colors",
          VARIANT_CLASS[variant],
          SIZE_CLASS[size],
          className,
        )}
        {...rest}
      >
        {children}
      </motion.a>
    );
  },
);
