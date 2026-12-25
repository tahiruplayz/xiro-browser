import {
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type Ref,
} from "react";
import { command, query, run } from "../api";
import { Icon, Logo } from "../icons";
import type { Snapshot, Suggestion, Tab } from "../types";
import { parseInternal, prettyUrl, rectOf, securityOf } from "../util";
import { openPage } from "./menus";
import type { OverlayController } from "./useOverlay";

export interface AddressHandle {
  focus(search: boolean): void;
}

interface Props {
  ref?: Ref<AddressHandle>;
  snapshot: Snapshot;
  tab: Tab | undefined;
  overlay: OverlayController;
  onBookmark: () => void;
}

function addressText(tab: Tab | undefined): string {
  if (!tab || tab.url === "about:blank") return "";
  return parseInternal(tab.url)?.page === "newtab" ? "" : tab.url;
}

/** How long typing pauses before the suggestion popup asks the engine. */
const SUGGEST_DELAY_MS = 60;

export function AddressBar({ ref, snapshot, tab, overlay, onBookmark }: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  const [focused, setFocused] = useState(false);
  const [list, setList] = useState<{ items: Suggestion[]; selected: number }>({ items: [], selected: 0 });
  const form = useRef<HTMLFormElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const typed = useRef("");
  const sequence = useRef(0);
  const suggestTimer = useRef(0);
  const focusedRef = useRef(false);
  const selectOnMouseUp = useRef(false);
  const pressing = useRef(false);
  const focusedAt = useRef(0);
  const blurTimer = useRef(0);

  const url = addressText(tab);
  const value = draft ?? url;
  const pretty = !focused && draft === null && tab ? prettyUrl(tab.url) : null;
  const security = tab ? securityOf(tab.url, tab.status, tab.untrusted) : "none";
  const web = !!tab && !parseInternal(tab.url);
  const searchPlaceholder = `Search with ${snapshot.window.settings.searchEngineName} or enter address`;

  const closeSuggestions = () => {
    sequence.current += 1;
    setList({ items: [], selected: 0 });
    overlay.hide("suggest");
  };

  const reset = () => {
    setDraft(null);
    closeSuggestions();
  };

  useImperativeHandle(ref, () => ({
    focus(search: boolean) {
      const element = input.current;
      if (!element) return;
      if (search) {
        typed.current = "";
        setDraft("");
      }
      element.focus();
      element.select();
    },
  }));

  // Another tab: forget what was typed.
  useEffect(() => {
    reset();
  }, [tab?.id]);

  // The page changed its address: keep what the user is editing.
  useEffect(() => {
    if (!focusedRef.current) setDraft(null);
  }, [tab?.url]);

  // The popup was closed elsewhere (a click on the page, or a suggestion).
  useEffect(() => {
    if (overlay.openKey !== "suggest" && !focusedRef.current && list.items.length > 0) {
      setList({ items: [], selected: 0 });
      setDraft(null);
    }
  }, [overlay.openKey]);

  const showSuggestions = (items: Suggestion[], selected: number) => {
    const element = form.current;
    if (!element || !tab) return;
    const anchor = rectOf(element);
    overlay.show("suggest", anchor, { kind: "suggestions", items, selected, width: anchor.width, tab: tab.id });
  };

  useEffect(() => () => {
    if (suggestTimer.current) window.clearTimeout(suggestTimer.current);
  }, []);

  // Typing a fourteen-letter query used to mean fourteen IPC calls and fourteen
  // SQLite queries, every keystroke, with the last thirteen answers thrown away.
  // The popup only needs the answer once the typing pauses.
  const change = (text: string) => {
    typed.current = text;
    setDraft(text);
    const current = ++sequence.current;
    if (suggestTimer.current) window.clearTimeout(suggestTimer.current);
    if (!text.trim() || !focusedRef.current) {
      closeSuggestions();
      return;
    }
    suggestTimer.current = window.setTimeout(() => {
      query({ type: "suggest", input: text })
        .then((items) => {
          if (current !== sequence.current || !focusedRef.current) return;
          setList({ items, selected: 0 });
          if (items.length > 0) showSuggestions(items, 0);
          else overlay.hide("suggest");
        })
        .catch((e) => console.error("suggest", e));
    }, SUGGEST_DELAY_MS);
  };

  const leave = () => {
    input.current?.blur();
    run({ type: "focusContent" });
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const element = input.current;
    if (!tab || !element) return;
    const chosen = list.selected > 0 ? list.items[list.selected] : undefined;
    const text = element.value.trim();
    if (!chosen && !text) return;
    reset();
    element.blur();
    if (chosen?.kind === "tab" && chosen.tab !== undefined) {
      run({ type: "activateTab", id: chosen.tab });
      return;
    }
    command({ type: "navigate", id: tab.id, input: chosen ? chosen.url : text }).catch((e) =>
      overlay.toast(String(e)),
    );
  };

  const move = (step: number) => {
    const count = list.items.length;
    if (count === 0) return;
    const selected = (list.selected + step + count) % count;
    setList({ items: list.items, selected });
    setDraft(selected === 0 ? typed.current : list.items[selected].url);
    showSuggestions(list.items, selected);
  };

  const keys = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (overlay.isOpen("suggest")) move(e.key === "ArrowDown" ? 1 : -1);
      else if (draft !== null) change(draft);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (draft !== null || overlay.isOpen("suggest")) {
        reset();
        requestAnimationFrame(() => input.current?.select());
      } else {
        leave();
      }
    } else if (e.key === "Enter" && e.altKey && value.trim()) {
      e.preventDefault();
      run({ type: "open", url: value.trim(), disposition: "newTab" });
      reset();
    }
  };

  const siteInfo = () => {
    if (!tab || !web || !form.current) return;
    overlay.toggle("siteInfo", () => {
      const anchor = rectOf(form.current!);
      const more = openPage(snapshot, "xiro://settings/permissions");
      overlay.show("siteInfo", anchor, { kind: "siteInfo", tab: tab.id, version: snapshot.versions.permissions, more }, {
        focus: true,
      });
    });
  };

  const popups = () => {
    if (!tab || !form.current) return;
    overlay.toggle("popups", () => {
      overlay.show(
        "popups",
        rectOf(form.current!),
        {
          kind: "menu",
          items: [
            {
              type: "header",
              label: tab.blockedPopups === 1 ? "A popup was blocked" : `${tab.blockedPopups} popups were blocked`,
              detail: "XIRO blocks windows that open without a click.",
            },
            { type: "separator" },
            { label: "Popup settings", icon: "settings", command: openPage(snapshot, "xiro://settings/privacy") },
          ],
        },
        { focus: true, align: "right" },
      );
    });
  };

  const icon =
    security === "internal" ? (
      <Logo size={15} />
    ) : security === "secure" ? (
      <Icon name="lock" size={14} />
    ) : security === "local" ? (
      <Icon name="info" size={14} />
    ) : security === "insecure" ? (
      <Icon name="warning" size={14} />
    ) : (
      <Icon name="search" size={14} />
    );

  return (
    <form className="address" ref={form} onSubmit={submit}>
      <button
        type="button"
        className={`icon-button small site-button${security === "insecure" ? " insecure" : ""}`}
        aria-label="Site information"
        data-security={security}
        title={web ? "Site information" : "XIRO page"}
        onClick={siteInfo}
      >
        {icon}
        {security === "insecure" && <span>Not secure</span>}
      </button>
      <div className="address-field">
        <input
          ref={input}
          aria-label="Address"
          className={pretty ? "ghost" : undefined}
          spellCheck={false}
          autoComplete="off"
          placeholder={searchPlaceholder}
          value={value}
          onChange={(e) => change(e.target.value)}
          onFocus={(e) => {
            window.clearTimeout(blurTimer.current);
            focusedRef.current = true;
            focusedAt.current = performance.now();
            setFocused(true);
            // A mouse press places the caret after this: select on release.
            if (!pressing.current) e.currentTarget.select();
          }}
          onBlur={() => {
            focusedRef.current = false;
            setFocused(false);
            // A click in the suggestion popup moves focus there first.
            blurTimer.current = window.setTimeout(() => {
              if (!focusedRef.current) overlay.hide("suggest");
            }, 250);
          }}
          onMouseDown={(e) => {
            pressing.current = true;
            window.addEventListener("mouseup", () => (pressing.current = false), { once: true });
            // A click back from the page focuses the input before `mousedown`.
            selectOnMouseUp.current = !focusedRef.current || performance.now() - focusedAt.current < 200;
            // A press inside a selection (even one kept while unfocused) only
            // places the caret after `mouseup`, undoing `select()`: clear it.
            if (selectOnMouseUp.current) {
              if (focusedRef.current) e.currentTarget.setSelectionRange(0, 0);
              else window.getSelection()?.removeAllRanges();
            }
          }}
          onMouseUp={(e) => {
            const element = e.currentTarget;
            if (selectOnMouseUp.current && element.selectionStart === element.selectionEnd) {
              e.preventDefault();
              element.select();
            }
            selectOnMouseUp.current = false;
          }}
          onKeyDown={keys}
        />
        {pretty && (
          <div className="pretty" aria-hidden="true">
            {pretty.prefix}
            <span className="host">{pretty.host}</span>
            <span className="rest">{pretty.rest}</span>
          </div>
        )}
      </div>
      {tab && web && Math.abs(tab.zoom - 1) > 0.001 && (
        <button
          type="button"
          className="chip"
          title="Reset zoom (Ctrl+0)"
          onClick={() => run({ type: "zoomReset", id: tab.id })}
        >
          {Math.round(tab.zoom * 100)}%
        </button>
      )}
      {tab && tab.blockedPopups > 0 && (
        <button type="button" className="chip" title="Popup blocked" aria-label="Popup blocked" onClick={popups}>
          <Icon name="popupBlocked" size={13} />
          {tab.blockedPopups}
        </button>
      )}
      {web && (
        <button
          type="button"
          className={`icon-button small star${snapshot.bookmarked ? " on" : ""}`}
          data-bookmark-star
          aria-label="Bookmark this page"
          aria-pressed={snapshot.bookmarked}
          title={snapshot.bookmarked ? "Edit bookmark (Ctrl+D)" : "Bookmark this page (Ctrl+D)"}
          onClick={onBookmark}
        >
          <Icon name="star" fill={snapshot.bookmarked} />
        </button>
      )}
    </form>
  );
}
