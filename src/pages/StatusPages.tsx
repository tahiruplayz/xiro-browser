// Pages XIRO draws instead of web content: an insecure-connection warning,
// a crashed tab, and the engine starting or failing.

import { run } from "../api";
import { Icon } from "../icons";
import type { Snapshot, Tab } from "../types";
import { hostOf } from "../util";

export function Insecure({ tab, url }: { tab: Tab; url: string }) {
  return (
    <div className="status-page">
      <span className="status-icon warn">
        <Icon name="warning" size={40} />
      </span>
      <h1>This site doesn't support a secure connection</h1>
      <p>
        <strong className="selectable">{hostOf(url)}</strong> could not be reached over HTTPS. If you continue, anyone on
        your network can see and change what you send and receive.
      </p>
      <div className="status-actions">
        <button
          className="button primary"
          onClick={() => run(tab.canGoBack ? { type: "goBack", id: tab.id } : { type: "closeTab", id: tab.id })}
        >
          {tab.canGoBack ? "Go back" : "Close tab"}
        </button>
        <button className="button" onClick={() => run({ type: "proceedInsecure", id: tab.id })}>
          Continue to HTTP site
        </button>
      </div>
    </div>
  );
}

export function Crashed({ tab, reason }: { tab: Tab; reason: string }) {
  return (
    <div className="status-page">
      <span className="status-icon">
        <Icon name="crash" size={44} />
      </span>
      <h1>This page stopped working</h1>
      <p>Its process ended unexpectedly. Your other tabs are not affected.</p>
      <small className="selectable">{reason}</small>
      <div className="status-actions">
        <button className="button primary" onClick={() => run({ type: "reload", id: tab.id })}>
          Reload page
        </button>
        <button className="button" onClick={() => run({ type: "closeTab", id: tab.id })}>
          Close tab
        </button>
      </div>
    </div>
  );
}

export function EngineState({ snapshot }: { snapshot: Snapshot }) {
  const engine = snapshot.engine;
  if (engine.state === "ready") return null;
  return (
    <div className="status-page">
      {engine.state === "starting" ? (
        <>
          <span className="spinner large" />
          <p>Starting the web engine…</p>
        </>
      ) : (
        <>
          <span className="status-icon warn">
            <Icon name="warning" size={40} />
          </span>
          <h1>XIRO can't show web pages</h1>
          <p className="selectable">{engine.message}</p>
          <p>XIRO needs the Microsoft Edge WebView2 Runtime. Install or repair it, then restart XIRO.</p>
        </>
      )}
    </div>
  );
}
