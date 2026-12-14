// Sileo toasts (https://github.com/hiaaryan/sileo, MIT) — Playora's
// toasts, re-themed to the app's liquid glass and nothing else.
// Sileo's physics, behaviour, API and defaults are untouched: the
// only changes are the theme — top-centre placement, a dark glass
// fill, and a white success accent (no green).
//
// The call signature matches the old kit toast: `toast(msg)` shows a
// plain message, so every existing showToast call site keeps working
// untouched. Sileo's own `sileo` API stays available for richer calls.
import { sileo, Toaster } from "sileo";
import "./sileo-toast.css";

/** Show a plain toast message — same signature as the old kit toast. */
export function toast(msg: string) {
  sileo.show({ title: msg });
}

/** The toast host: one instance near the app root, top-centre. */
export function SileoToaster() {
  return (
    <Toaster
      position="top-center"
      offset={72}
      // Sileo names the theme by the toast surface it produces, not
      // the app: "light" is the dark surface (#1a1a1a) with light
      // text, "dark" is the light surface (#f2f2f2) with dark text.
      // Playora is dark, so the toast surface is dark too — hence
      // "light". Do not "fix" this to "dark": that is the white toast.
      theme="light"
      // The glass tint: Sileo paints its gooey surface with `fill`.
      // A translucent dark fill is the glass look — the blob shape
      // itself cannot take a backdrop blur, so the tint is the
      // honest approximation, matching the old kit toast's dark
      // translucent surface.
      options={{ fill: "rgba(22, 22, 24, 0.78)" }}
    />
  );
}

// Re-export Sileo's own API for call sites that need more than a message.
export { sileo };
