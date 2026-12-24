import type { Ref } from "react";
import { query, run } from "../api";
import { Icon } from "../icons";
import type { Snapshot, Tab, ToolbarButtonName } from "../types";
import { parseInternal, rectOf } from "../util";
import { AddressBar, type AddressHandle } from "./AddressBar";
import { mainMenu, openPage, profileMenu } from "./menus";
import type { OverlayController } from "./useOverlay";

export function WindowControls({ snapshot, side }: { snapshot: Snapshot; side: "left" | "right" }) {
  const left = snapshot.window.settings.windowButtonsLeft;
  if (left !== (side === "left")) return null;
  const maximized = snapshot.window.maximized;
  const buttons = [
    { name: "close", label: "Close window", icon: "close" as const, type: "closeWindow" as const },
    { name: "minimize", label: "Minimize", icon: "minus" as const, type: "minimize" as const },
    {
      name: "maximize",
      label: maximized ? "Restore" : "Maximize",
      icon: "window" as const,
      type: "toggleMaximize" as const,
    },
  ];
  // macOS order on the left, Windows order on the right.
  const ordered = left ? buttons : [buttons[1], buttons[2], buttons[0]];
  return (
    <div className={left ? "traffic" : "window-buttons"}>
      {ordered.map((b) => (
        <button
          key={b.name}
          className={b.name}
          aria-label={b.label}
          title={b.label}
          onClick={() => run({ type: b.type })}
        >
          <Icon name={b.icon} size={left ? 8 : 14} />
        </button>
      ))}
    </div>
  );
}

interface Props {
  snapshot: Snapshot;
  tab: Tab | undefined;
  overlay: OverlayController;
  address: Ref<AddressHandle>;
  onBookmark: () => void;
}

export function Toolbar({ snapshot, tab, overlay, address, onBookmark }: Props) {
  const { downloads, window: info } = snapshot;
  const web = !!tab && !parseInternal(tab.url);
  // The user decides which buttons are in the toolbar and in what order; the
  // address bar always stays between the first group and the rest.
  const shown = new Set(info.settings.toolbarButtons);
  const wanted = (button: ToolbarButtonName) => shown.has(button);

  const downloadsPopup = (element: Element) =>
    overlay.toggle("downloads", () =>
      overlay.show(
        "downloads",
        rectOf(element),
        { kind: "downloads", version: snapshot.versions.downloads, more: openPage(snapshot, "xiro://downloads") },
        { focus: true, align: "right" },
      ),
    );

  const profilePopup = (element: Element) => {
    const anchor = rectOf(element);
    overlay.toggle("profile", () => {
      query({ type: "profiles" })
        .then((profiles) =>
          overlay.show("profile", anchor, { kind: "menu", items: profileMenu(profiles, snapshot) }, {
            focus: true,
            align: "right",
          }),
        )
        .catch((e) => console.error(e));
    });
  };

  const menuPopup = (element: Element) =>
    overlay.toggle("menu", () =>
      overlay.show("menu", rectOf(element), { kind: "menu", items: mainMenu(snapshot, tab) }, {
        focus: true,
        align: "right",
      }),
    );

  return (
    <div className="toolbar" role="toolbar">
      {wanted("back") && (
      <button
        className="icon-button"
        aria-label="Back"
        title="Back (Alt+Left)"
        disabled={!tab?.canGoBack}
        onClick={() => tab && run({ type: "goBack", id: tab.id })}
      >
        <Icon name="back" />
      </button>
      )}
      {wanted("forward") && (
      <button
        className="icon-button"
        aria-label="Forward"
        title="Forward (Alt+Right)"
        disabled={!tab?.canGoForward}
        onClick={() => tab && run({ type: "goForward", id: tab.id })}
      >
        <Icon name="forward" />
      </button>
      )}
      {wanted("reload") && (tab?.loading ? (
        <button className="icon-button" aria-label="Stop" title="Stop (Esc)" onClick={() => run({ type: "stop", id: tab.id })}>
          <Icon name="stop" />
        </button>
      ) : (
        <button
          className="icon-button"
          aria-label="Reload"
          title="Reload (Ctrl+R)"
          disabled={!web}
          onClick={(e) => tab && run({ type: "reload", id: tab.id, ignoreCache: e.shiftKey })}
        >
          <Icon name="reload" />
        </button>
      ))}
      {info.settings.showHomeButton && wanted("home") && (
        <button className="icon-button" aria-label="Home" title="Home (Alt+Home)" onClick={() => run({ type: "goHome" })}>
          <Icon name="home" />
        </button>
      )}

      <AddressBar ref={address} snapshot={snapshot} tab={tab} overlay={overlay} onBookmark={onBookmark} />

      {wanted("downloads") && (
      <button
        className={`icon-button download-button${downloads.attention ? " attention" : ""}`}
        data-downloads
        aria-label="Downloads"
        aria-expanded={overlay.openKey === "downloads"}
        title="Downloads (Ctrl+J)"
        onClick={(e) => downloadsPopup(e.currentTarget)}
      >
        <Icon name="download" />
        {downloads.active > 0 && <DownloadRing progress={downloads.progress} />}
      </button>
      )}
      {wanted("profile") && (
      <button
        className="icon-button profile-button"
        aria-label={info.private ? "Private window" : `Profile: ${info.profile.name}`}
        aria-expanded={overlay.openKey === "profile"}
        title={info.private ? "Private window" : info.profile.name}
        onClick={(e) => profilePopup(e.currentTarget)}
      >
        {info.private ? (
          <Icon name="incognito" size={18} />
        ) : (
          <span className="avatar" style={{ background: info.profile.color }}>
            {info.profile.name.slice(0, 1)}
          </span>
        )}
      </button>
      )}
      {wanted("menu") && (
      <button
        className="icon-button"
        aria-label="Menu"
        aria-expanded={overlay.openKey === "menu"}
        title="Menu"
        onClick={(e) => menuPopup(e.currentTarget)}
      >
        <Icon name="menu" />
      </button>
      )}
    </div>
  );
}

function DownloadRing({ progress }: { progress: number | null }) {
  const radius = 12;
  const length = 2 * Math.PI * radius;
  const value = progress ?? 0.25;
  return (
    <svg className="download-ring" viewBox="0 0 30 30" aria-hidden="true">
      <circle className="track" cx="15" cy="15" r={radius} />
      <circle
        className="value"
        cx="15"
        cy="15"
        r={radius}
        strokeDasharray={length}
        strokeDashoffset={length * (1 - Math.min(1, Math.max(0, value)))}
      />
    </svg>
  );
}
