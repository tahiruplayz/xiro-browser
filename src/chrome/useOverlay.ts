// The window's popup (menus, suggestions, editors, toasts). The popup is its
// own WebView above the page; the engine tells us when it closes itself.

import { useMemo, useRef, useState } from "react";
import { run } from "../api";
import type { Anchor, OverlayContent } from "../types";

type Body = OverlayContent extends infer C ? (C extends OverlayContent ? Omit<C, "private" | "theme"> : never) : never;

export interface OverlayOptions {
  focus?: boolean;
  align?: "left" | "right";
}

export interface OverlayController {
  openKey: string | null;
  show(key: string, anchor: Anchor, body: Body, options?: OverlayOptions): void;
  /** Replaces the content of the popup if `key` is still open. */
  update(key: string, body: Body): void;
  hide(key?: string): void;
  /** Opens or closes, without reopening a popup the same click just closed. */
  toggle(key: string, open: () => void): void;
  isOpen(key: string): boolean;
  /** Where the most recent popup was opened. */
  lastAnchor(): Anchor | null;
  /** The engine closed the popup. */
  closed(reason: "dismiss" | "blur"): void;
  toast(text: string): void;
}

const TOAST_MS = 3500;

export type Appearance = Pick<OverlayContent, "private" | "theme">;

export function useOverlay(appearance: () => Appearance): OverlayController {
  const current = useRef<{ key: string; anchor: Anchor; options: OverlayOptions } | null>(null);
  const blurred = useRef<{ key: string; at: number } | null>(null);
  const pending = useRef<string | null>(null);
  const timer = useRef(0);
  const recent = useRef<Anchor | null>(null);
  const appearanceRef = useRef(appearance);
  appearanceRef.current = appearance;
  const [openKey, setOpenKey] = useState<string | null>(null);

  const controller = useMemo(() => {
    const send = (body: Body) => {
      const open = current.current;
      if (!open) return;
      run({
        type: "showOverlay",
        anchor: open.anchor,
        content: { ...body, ...appearanceRef.current() } as OverlayContent,
        focus: open.options.focus ?? false,
        align: open.options.align ?? "left",
      });
    };
    const set = (value: typeof current.current) => {
      current.current = value;
      setOpenKey(value?.key ?? null);
    };
    const flushToast = () => {
      const text = pending.current;
      if (text) {
        pending.current = null;
        toast(text);
      }
    };
    const show = (key: string, anchor: Anchor, body: Body, options: OverlayOptions = {}) => {
      window.clearTimeout(timer.current);
      if (key !== "toast") recent.current = anchor;
      set({ key, anchor, options });
      send(body);
    };
    const hide = (key?: string) => {
      if (!current.current || (key && current.current.key !== key)) return;
      set(null);
      run({ type: "hideOverlay" });
      if (key !== "toast") flushToast();
    };
    const toast = (text: string) => {
      if (current.current && current.current.key !== "toast") {
        pending.current = text;
        return;
      }
      const anchor = { x: window.innerWidth - 8, y: chromeBottom() + 6, width: 0, height: 0 };
      show("toast", anchor, { kind: "toast", text }, { align: "right" });
      timer.current = window.setTimeout(() => hide("toast"), TOAST_MS);
    };
    return {
      show,
      hide,
      toast,
      update(key: string, body: Body) {
        if (current.current?.key === key) send(body);
      },
      toggle(key: string, open: () => void) {
        const last = blurred.current;
        blurred.current = null;
        if (current.current?.key === key) hide(key);
        else if (!(last && last.key === key && performance.now() - last.at < 350)) open();
      },
      isOpen(key: string) {
        return current.current?.key === key;
      },
      lastAnchor() {
        return recent.current;
      },
      closed(reason: "dismiss" | "blur") {
        if (current.current && reason === "blur") {
          blurred.current = { key: current.current.key, at: performance.now() };
        }
        set(null);
        flushToast();
      },
    };
  }, []);

  return { ...controller, openKey };
}

function chromeBottom(): number {
  return document.querySelector(".chrome")?.getBoundingClientRect().bottom ?? 90;
}
