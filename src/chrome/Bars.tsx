// The bars under the toolbar: bookmarks, find in page and permission prompts.

import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { run } from "../api";
import { Icon } from "../icons";
import type { BookmarkNode, PromptInfo, Snapshot, Tab } from "../types";
import { hostOf, letterTile, rectOf } from "../util";
import { barMenu, bookmarkMenu, folderMenu } from "./menus";
import type { OverlayController } from "./useOverlay";

export function SiteIcon({ url, favicon }: { url: string; favicon?: string | null }) {
  if (favicon) return <img className="favicon" src={favicon} alt="" draggable={false} />;
  const tile = letterTile(url);
  return (
    <span className="tile-letter" style={{ background: tile.color }}>
      {tile.letter}
    </span>
  );
}

interface BookmarksBarProps {
  folder: BookmarkNode | undefined;
  tab: Tab | undefined;
  snapshot: Snapshot;
  overlay: OverlayController;
}

export function BookmarksBar({ folder, tab, snapshot, overlay }: BookmarksBarProps) {
  const items = useRef<HTMLDivElement>(null);
  const [overflow, setOverflow] = useState(false);
  const children = folder?.children ?? [];

  useLayoutEffect(() => {
    const element = items.current;
    if (!element) return;
    const measure = () => setOverflow(element.scrollWidth > element.clientWidth + 1);
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    measure();
    return () => observer.disconnect();
  }, [folder]);

  const open = (node: BookmarkNode, e: MouseEvent<HTMLElement>) => {
    if (node.folder) {
      const anchor = rectOf(e.currentTarget);
      overlay.toggle(`menu:folder:${node.id}`, () =>
        overlay.show(`menu:folder:${node.id}`, anchor, { kind: "menu", items: folderMenu(node, tab) }, { focus: true }),
      );
    } else if (node.url) {
      if (e.ctrlKey || e.button === 1 || !tab) run({ type: "open", url: node.url, disposition: "backgroundTab" });
      else run({ type: "navigate", id: tab.id, input: node.url });
    }
  };

  const context = (e: MouseEvent, node?: BookmarkNode) => {
    e.preventDefault();
    e.stopPropagation();
    const key = node ? `menu:bookmark:${node.id}` : "menu:bar";
    const content = node ? bookmarkMenu(node, snapshot) : barMenu(snapshot);
    overlay.show(key, { x: e.clientX, y: e.clientY, width: 0, height: 0 }, { kind: "menu", items: content }, {
      focus: true,
    });
  };

  return (
    <div className="bookmarks-bar" onContextMenu={(e) => context(e)}>
      <div className="bookmarks-items" ref={items}>
        {children.length === 0 && (
          <span className="bookmarks-empty">Bookmarks you save to the bookmarks bar appear here.</span>
        )}
        {children.map((node) => (
          <button
            key={node.id}
            className="bookmark"
            title={node.url ? `${node.title}\n${node.url}` : node.title}
            onClick={(e) => open(node, e)}
            onAuxClick={(e) => e.button === 1 && !node.folder && open(node, e)}
            onMouseDown={(e) => e.button === 1 && e.preventDefault()}
            onContextMenu={(e) => context(e, node)}
          >
            {node.folder ? <Icon name="folder" size={14} /> : <SiteIcon url={node.url ?? ""} />}
            <span>{node.title || hostOf(node.url ?? "")}</span>
          </button>
        ))}
      </div>
      {overflow && folder && (
        <button
          className="icon-button small"
          aria-label="All bookmarks"
          title="All bookmarks"
          onClick={(e) => {
            const anchor = rectOf(e.currentTarget);
            overlay.toggle("menu:overflow", () =>
              overlay.show("menu:overflow", anchor, { kind: "menu", items: folderMenu(folder, tab) }, {
                focus: true,
                align: "right",
              }),
            );
          }}
        >
          <Icon name="chevronsRight" size={14} />
        </button>
      )}
    </div>
  );
}

interface FindBarProps {
  tab: Tab;
  snapshot: Snapshot;
  initial: string;
  /** Bumped to move the keyboard back to the field (Ctrl+F). */
  focusKey: number;
  onText: (text: string) => void;
  onClose: () => void;
}

export function FindBar({ tab, snapshot, initial, focusKey, onText, onClose }: FindBarProps) {
  const [text, setText] = useState(initial);
  const [matchCase, setMatchCase] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const info = snapshot.find?.tab === tab.id && snapshot.find.text === text ? snapshot.find : null;

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [focusKey]);

  useEffect(() => {
    if (initial) run({ type: "find", id: tab.id, text: initial, matchCase: false });
  }, []);

  const search = (value: string, matching: boolean) => {
    setText(value);
    onText(value);
    run({ type: "find", id: tab.id, text: value, matchCase: matching });
  };

  const next = (forward: boolean) => {
    if (text) run({ type: "findNext", id: tab.id, forward });
  };

  return (
    <div className="bar find-bar">
      <Icon name="find" />
      <input
        ref={input}
        className="text-input"
        aria-label="Find in page"
        placeholder="Find in page"
        spellCheck={false}
        value={text}
        onChange={(e) => search(e.target.value, matchCase)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            next(!e.shiftKey);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            onClose();
          }
        }}
      />
      <span className={`find-count${info && text && info.matches === 0 ? " none" : ""}`} aria-live="polite">
        {!text || !info ? "" : info.matches === 0 ? "No matches" : `${info.active} of ${info.matches}`}
      </span>
      <button className="icon-button small" aria-label="Previous match" title="Previous (Shift+Enter)" onClick={() => next(false)}>
        <Icon name="chevronDown" size={14} />
      </button>
      <button className="icon-button small" aria-label="Next match" title="Next (Enter)" onClick={() => next(true)}>
        <Icon name="chevronRight" size={14} />
      </button>
      <label className="check-label">
        <input
          type="checkbox"
          checked={matchCase}
          onChange={(e) => {
            setMatchCase(e.target.checked);
            search(text, e.target.checked);
          }}
        />
        Match case
      </label>
      <span className="spacer" />
      <button className="icon-button small" aria-label="Close find bar" title="Close (Esc)" onClick={onClose}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}

export function PermissionBar({ prompt }: { prompt: PromptInfo }) {
  const [remember, setRemember] = useState(true);
  const answer = (allow: boolean, keep = remember) =>
    run({ type: "answerPermission", request: prompt.request, allow, remember: keep });

  return (
    <div className="bar permission-bar" role="alertdialog" aria-label="Permission request">
      <Icon name="shield" />
      <span className="message">
        <strong>{hostOf(prompt.origin) || prompt.origin}</strong> wants to {prompt.phrase}
      </span>
      <span className="spacer" />
      <label className="check-label">
        <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
        Remember
      </label>
      <button className="button" onClick={() => answer(false)}>
        Block
      </button>
      <button className="button primary" onClick={() => answer(true)}>
        Allow
      </button>
      <button className="icon-button small" aria-label="Dismiss" title="Not now" onClick={() => answer(false, false)}>
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
