// Deliberately minimal chrome for the multi-WebView2 proof of concept:
// a tab selector, back / forward / reload and an address field. The premium
// interface is milestone M3.
import { useCallback, useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { api, type Snapshot, type Tab } from "./api";

const BLANK = "about:blank";

function tabLabel(tab: Tab): string {
  if (tab.url === BLANK) return "New Tab";
  return tab.title || tab.url;
}

function addressText(tab: Tab | undefined): string {
  if (!tab || tab.url === BLANK) return "";
  return tab.url;
}

export default function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const addressRef = useRef<HTMLInputElement>(null);
  const chromeRef = useRef<HTMLDivElement>(null);

  const active = snapshot?.tabs.find((t) => t.id === snapshot.active);

  useEffect(() => {
    let disposed = false;
    const unlisten = [
      api.onState((s) => !disposed && setSnapshot(s)),
      api.onFocusAddress(() => {
        setDraft(null);
        requestAnimationFrame(() => addressRef.current?.select());
      }),
    ];
    // Fetch once after subscribing so no update can be missed.
    Promise.all(unlisten).then(() => api.getState().then((s) => !disposed && setSnapshot(s)));
    return () => {
      disposed = true;
      unlisten.forEach((p) => p.then((off) => off()));
    };
  }, []);

  // The engine places web content below the chrome; tell it how tall we are.
  useEffect(() => {
    const el = chromeRef.current;
    if (!el) return;
    const report = () => void api.setChromeHeight(el.getBoundingClientRect().height);
    const observer = new ResizeObserver(report);
    observer.observe(el);
    report();
    return () => observer.disconnect();
  }, []);

  // Drop the typed draft when switching tabs.
  useEffect(() => {
    setDraft(null);
    setError(null);
  }, [active?.id]);

  // When the page changes its own URL, keep what the user is typing.
  useEffect(() => {
    if (document.activeElement !== addressRef.current) setDraft(null);
    setError(null);
  }, [active?.url]);

  const newTab = useCallback(async () => {
    await api.newTab();
    requestAnimationFrame(() => addressRef.current?.focus());
  }, []);

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const ctrl = e.ctrlKey && !e.altKey;
      let handled = true;
      if (ctrl && e.key.toLowerCase() === "t") void newTab();
      else if (ctrl && e.key.toLowerCase() === "w" && active) void api.closeTab(active.id);
      else if (ctrl && e.key.toLowerCase() === "l") addressRef.current?.select();
      else if (ctrl && e.key === "Tab") void api.cycleTab(!e.shiftKey);
      else if ((ctrl && e.key.toLowerCase() === "r") || e.key === "F5") {
        if (active) void api.reload(active.id);
      } else if (e.altKey && e.key === "ArrowLeft" && active) void api.goBack(active.id);
      else if (e.altKey && e.key === "ArrowRight" && active) void api.goForward(active.id);
      else handled = false;
      if (handled) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, newTab]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!active) return;
    const input = draft ?? addressText(active);
    if (!input.trim()) return;
    try {
      setError(null);
      await api.navigate(active.id, input);
      setDraft(null);
      addressRef.current?.blur();
      await api.focusContent();
    } catch (err) {
      setError(String(err));
    }
  }

  function addressKeys(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === "Escape") {
      setDraft(null);
      setError(null);
      e.currentTarget.blur();
    }
  }

  const engine = snapshot?.engine;
  const statusNote =
    error ??
    (active?.status.kind === "crashed"
      ? "This tab crashed. Press reload."
      : active?.status.kind === "error"
        ? `Couldn't load page (${active.status.code})`
        : active && active.blockedPopups > 0
          ? `Popup blocked (${active.blockedPopups})`
          : null);

  return (
    <div className="app" onContextMenu={(e) => e.preventDefault()}>
      <div className="chrome" ref={chromeRef}>
        <div className="tabstrip" role="tablist">
          {snapshot?.tabs.map((tab) => (
            <div
              key={tab.id}
              role="tab"
              aria-selected={tab.id === snapshot.active}
              className={`tab ${tab.id === snapshot.active ? "active" : ""} ${tab.private ? "private" : ""}`}
              title={tab.url}
              onMouseDown={(e) => {
                if (e.button === 0) void api.activateTab(tab.id);
              }}
              onAuxClick={(e) => {
                if (e.button === 1) void api.closeTab(tab.id);
              }}
            >
              {tab.loading ? (
                <span className="spinner" aria-label="Loading" />
              ) : (
                <span className={`dot ${tab.status.kind}`} />
              )}
              <span className="tab-title">{tabLabel(tab)}</span>
              <button
                className="tab-close"
                aria-label="Close tab"
                onMouseDown={(e) => e.stopPropagation()}
                onClick={() => void api.closeTab(tab.id)}
              >
                ×
              </button>
            </div>
          ))}
          <button className="new-tab" aria-label="New tab" title="New tab (Ctrl+T)" onClick={() => void newTab()}>
            +
          </button>
        </div>

        <div className="toolbar">
          <NavButton
            label="Back"
            disabled={!active?.canGoBack}
            onClick={() => active && void api.goBack(active.id)}
            path="M15 5l-7 7 7 7"
          />
          <NavButton
            label="Forward"
            disabled={!active?.canGoForward}
            onClick={() => active && void api.goForward(active.id)}
            path="M9 5l7 7-7 7"
          />
          {active?.loading ? (
            <NavButton label="Stop" onClick={() => void api.stop(active.id)} path="M6 6l12 12M18 6L6 18" />
          ) : (
            <NavButton
              label="Reload"
              disabled={!active}
              onClick={() => active && void api.reload(active.id)}
              path="M19 12a7 7 0 1 1-2.05-4.95M19 4v4h-4"
            />
          )}
          <form className="address" onSubmit={submit}>
            <input
              ref={addressRef}
              aria-label="Address"
              spellCheck={false}
              placeholder="Search or enter address"
              value={draft ?? addressText(active)}
              onChange={(e) => setDraft(e.target.value)}
              onFocus={(e) => e.currentTarget.select()}
              onKeyDown={addressKeys}
            />
          </form>
          {statusNote && <span className="status-note">{statusNote}</span>}
        </div>
      </div>

      {/* Web content is drawn by native WebViews on top of this area. */}
      <main className="content">
        {engine?.state === "starting" && <p>Starting the WebView2 engine…</p>}
        {engine?.state === "failed" && <p className="failed">{engine.message}</p>}
      </main>
    </div>
  );
}

function NavButton(props: { label: string; path: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button className="nav" aria-label={props.label} title={props.label} disabled={props.disabled} onClick={props.onClick}>
      <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
        <path d={props.path} fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    </button>
  );
}
