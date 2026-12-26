// A XIRO window's own UI: title bar with tabs, toolbar and bars, and the
// built-in pages. Web content is drawn by native WebViews over the page area.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { command, listen, query, run } from "../api";
import { Icon } from "../icons";
import { Bookmarks } from "../pages/Bookmarks";
import { Downloads } from "../pages/Downloads";
import { History } from "../pages/History";
import { NewTab } from "../pages/NewTab";
import { Search } from "../pages/Search";
import { Settings } from "../pages/settings/Settings";
import { Crashed, EngineState, Insecure } from "../pages/StatusPages";
import { useQuery } from "../pages/useQuery";
import type { BookmarkNode, FolderOption, Group, OverlayEvent, Snapshot, Tab, TabId, UiEvent } from "../types";
import { parseInternal, rectOf, setTheme } from "../util";
import type { AddressHandle } from "./AddressBar";
import { BookmarksBar, FindBar, PermissionBar } from "./Bars";
import { folderMenu, mainMenu, openPage } from "./menus";
import { groupAnchor, TabStrip } from "./TabStrip";
import { Toolbar, WindowControls } from "./Toolbar";
import { VerticalTabs } from "./VerticalTabs";
import { useOverlay } from "./useOverlay";
import "./chrome.css";
import "../pages/pages.css";

function folderOptions(nodes: BookmarkNode[], depth = 0, out: FolderOption[] = []): FolderOption[] {
  for (const node of nodes) {
    if (!node.folder) continue;
    out.push({ id: node.id, label: `${"\u2003".repeat(depth)}${node.title}` });
    folderOptions(node.children, depth + 1, out);
  }
  return out;
}

/** True for the parts of the title bar that are not a control. */
function isBackground(target: HTMLElement): boolean {
  return !target.closest("button, input, .tab, .vtab, .private-badge, [data-no-drag]");
}

/** Starts Windows' own move loop, so snapping and double-click behave natively. */
function startDrag(event: React.PointerEvent) {
  if (event.button !== 0) return;
  if (!isBackground(event.target as HTMLElement)) return;
  void command({ type: "windowDrag", mode: "move" }).catch(() => undefined);
}

function findNode(nodes: BookmarkNode[], id: number): BookmarkNode | undefined {
  for (const node of nodes) {
    const found = node.id === id ? node : findNode(node.children, id);
    if (found) return found;
  }
  return undefined;
}

export default function App() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [findTab, setFindTab] = useState<TabId | null>(null);
  const [findKey, setFindKey] = useState(0);
  const [pendingGroup, setPendingGroup] = useState<number | null>(null);
  const lastFind = useRef("");
  const address = useRef<AddressHandle>(null);
  // A focus request that arrived before the address bar was drawn.
  const pendingFocus = useRef<boolean | null>(null);
  const chrome = useRef<HTMLDivElement>(null);
  const vertical = useRef<HTMLDivElement>(null);
  const latest = useRef<Snapshot | null>(null);
  latest.current = snapshot;
  const overlay = useOverlay(() => ({
    private: !!latest.current?.window.private,
    theme: latest.current?.window.settings.colorScheme ?? "system",
  }));

  const tab: Tab | undefined = snapshot?.tabs.find((t) => t.id === snapshot.active);
  const settings = snapshot?.window.settings;
  const [bookmarks] = useQuery({ type: "bookmarks" }, snapshot?.versions.bookmarks);

  const activeTab = () => latest.current?.tabs.find((t) => t.id === latest.current?.active);
  const fail = (e: unknown) => overlay.toast(String(e));

  const openFind = (id: TabId) => {
    setFindTab(id);
    setFindKey((k) => k + 1);
  };

  const closeFind = () => {
    if (findTab !== null) run({ type: "findClose", id: findTab });
    setFindTab(null);
    run({ type: "focusContent" });
  };

  const showEditor = async (node: BookmarkNode | null, created: boolean, parent = 1) => {
    const tree = await query({ type: "bookmarks" });
    const star = document.querySelector("[data-bookmark-star]") ?? document.querySelector(".address");
    if (!star) return;
    overlay.show(
      "bookmark",
      rectOf(star),
      {
        kind: "bookmarkEditor",
        id: node?.id ?? 0,
        title: node?.title ?? "",
        url: node?.url ?? "",
        parent: node?.parent ?? parent,
        created,
        folders: folderOptions(tree),
      },
      { focus: true, align: "right" },
    );
  };

  const bookmarkActive = () => {
    const current = activeTab();
    if (!current) return;
    command<{ bookmark: BookmarkNode | null; created: boolean }>({ type: "bookmarkPage", id: current.id })
      .then((result) => result.bookmark && showEditor(result.bookmark, result.created))
      .catch(fail);
  };

  const fromPopup = (event: OverlayEvent) => {
    const current = latest.current;
    if (!current) return;
    switch (event.kind) {
      case "find": {
        const id = current.active;
        if (id !== null) openFind(id);
        break;
      }
      case "editBookmark":
        query({ type: "bookmarks" })
          .then((tree) => {
            const node = findNode(tree, event.id);
            if (node) return showEditor(node, false);
          })
          .catch(fail);
        break;
      case "openFolder":
        query({ type: "bookmarks" })
          .then((tree) => {
            const node = findNode(tree, event.id);
            const anchor = overlay.lastAnchor();
            if (node && anchor) {
              overlay.show(`menu:folder:${node.id}`, anchor, { kind: "menu", items: folderMenu(node, activeTab()) }, {
                focus: true,
              });
            }
          })
          .catch(fail);
        break;
      case "addFolder":
        showEditor(null, true, event.parent).catch(fail);
        break;
      case "bookmarkPage":
        bookmarkActive();
        break;
      case "editGroup":
        setPendingGroup(event.group);
        break;
      case "error":
        overlay.toast(event.message);
        break;
    }
  };

  const onUiEvent = (event: UiEvent) => {
    switch (event.type) {
      case "focusAddress":
        overlay.hide();
        if (address.current) address.current.focus(event.search);
        else pendingFocus.current = event.search;
        break;
      case "toast":
        overlay.toast(event.text);
        break;
      case "zoom":
        if (event.tab === latest.current?.active && !overlay.isOpen("menu")) {
          overlay.toast(`Zoom ${Math.round(event.factor * 100)}%`);
        }
        break;
      case "downloadStarted":
        overlay.toast("Download started");
        break;
      case "bookmarkPage":
        bookmarkActive();
        break;
      case "find":
        openFind(event.tab);
        break;
      case "fromPopup":
        fromPopup(event.event);
        break;
      case "overlayClosed":
        overlay.closed(event.reason);
        break;
    }
  };

  const handler = useRef(onUiEvent);
  handler.current = onUiEvent;

  useEffect(() => {
    let disposed = false;
    const off = [
      listen<Snapshot>("browser://state", (s) => !disposed && setSnapshot(s)),
      listen<UiEvent>("browser://ui", (e) => !disposed && handler.current(e)),
    ];
    // Subscribe first: this query releases events queued for the UI.
    Promise.all(off)
      .then(() => query({ type: "state" }))
      .then((s) => !disposed && setSnapshot(s))
      .catch((e) => console.error(e));
    return () => {
      disposed = true;
      off.forEach((p) => p.then((f) => f()));
    };
  }, []);

  // The engine places web content below the chrome; tell it how tall we are.
  useLayoutEffect(() => {
    const element = chrome.current;
    if (!element) return;
    const report = () => run({ type: "setChromeHeight", height: element.getBoundingClientRect().height });
    const observer = new ResizeObserver(report);
    observer.observe(element);
    report();
    return () => observer.disconnect();
  }, [!!snapshot]);

  // A vertical tab strip is taken out of the page area, so the engine is told
  // how wide it is; without it, web content would sit underneath the tabs.
  useLayoutEffect(() => {
    const element = vertical.current;
    const strip = element?.querySelector(".vtabs") ?? null;
    const report = () => {
      const width = strip ? strip.getBoundingClientRect().width : 0;
      run({ type: "setChromeInset", width });
    };
    if (!strip) {
      run({ type: "setChromeInset", width: 0 });
      return;
    }
    const observer = new ResizeObserver(report);
    observer.observe(strip);
    report();
    return () => observer.disconnect();
  }, [settings?.verticalTabs, !!snapshot]);

  useLayoutEffect(() => {
    if (!snapshot) return;
    const root = document.documentElement.classList;
    root.toggle("private", snapshot.window.private);
    root.toggle("fullscreen", snapshot.window.fullscreen);
    root.toggle("reduce-motion", snapshot.window.settings.reduceMotion);
    // Performance mode is a real switch: CSS keys off this attribute, and pages
    // that animate (the new tab wallpaper) read it from the snapshot.
    document.documentElement.dataset.perf = snapshot.window.settings.performanceMode;
    setTheme(snapshot.window.settings.colorScheme);
  }, [
    snapshot?.window.private,
    snapshot?.window.fullscreen,
    snapshot?.window.settings.reduceMotion,
    snapshot?.window.settings.performanceMode,
    snapshot?.window.settings.colorScheme,
  ]);

  // Keep open popups in step with what they show.
  useEffect(() => {
    if (snapshot) {
      overlay.update("downloads", {
        kind: "downloads",
        version: snapshot.versions.downloads,
        more: openPage(snapshot, "xiro://downloads"),
      });
    }
  }, [snapshot?.versions.downloads]);

  useEffect(() => {
    if (snapshot) overlay.update("menu", { kind: "menu", items: mainMenu(snapshot, tab) });
  }, [tab?.zoom]);

  // A new group is edited once its chip has been drawn.
  useEffect(() => {
    const group = snapshot?.groups.find((g) => g.id === pendingGroup);
    if (group) {
      setPendingGroup(null);
      editGroup(group);
    }
  }, [pendingGroup, snapshot?.groups]);

  const editGroup = (group: Group) => {
    overlay.show(`group:${group.id}`, groupAnchor(group), { kind: "group", group }, { focus: true });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const current = activeTab();
      if (overlay.openKey) overlay.hide();
      else if (current && findTab === current.id) closeFind();
      else if (current?.loading) run({ type: "stop", id: current.id });
    };
    // Mouse back and forward buttons.
    const onButton = (e: MouseEvent) => {
      if (e.button !== 3 && e.button !== 4) return;
      e.preventDefault();
      const current = activeTab();
      if (current && e.type === "mouseup") run({ type: e.button === 3 ? "goBack" : "goForward", id: current.id });
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onButton);
    window.addEventListener("mouseup", onButton);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onButton);
      window.removeEventListener("mouseup", onButton);
    };
  });

  useLayoutEffect(() => {
    if (pendingFocus.current === null || !address.current) return;
    address.current.focus(pendingFocus.current);
    pendingFocus.current = null;
  });

  // Nothing to draw (and no height to report) until the engine answers.
  if (!snapshot || !settings) return null;

  const internal = tab ? parseInternal(tab.url) : null;
  const status = tab?.status;
  const bar = bookmarks?.find((n) => n.id === 1);

  let page = null;
  if (snapshot.engine.state !== "ready" && !internal) {
    page = <EngineState snapshot={snapshot} />;
  } else if (tab && status?.kind === "insecure") {
    page = <Insecure tab={tab} url={status.url} />;
  } else if (tab && status?.kind === "crashed") {
    page = <Crashed tab={tab} reason={status.reason} />;
  } else if (tab && internal) {
    const key = `${tab.id}:${internal.page}`;
    switch (internal.page) {
      case "newtab":
        page = <NewTab key={key} snapshot={snapshot} tab={tab} onError={overlay.toast} />;
        break;
      case "history":
        page = <History key={key} snapshot={snapshot} tab={tab} />;
        break;
      case "bookmarks":
        page = <Bookmarks key={key} snapshot={snapshot} tab={tab} onError={overlay.toast} />;
        break;
      case "downloads":
        page = <Downloads key={key} snapshot={snapshot} />;
        break;
      case "settings":
        page = <Settings key={key} snapshot={snapshot} tab={tab} section={internal.section} onError={overlay.toast} />;
        break;
      case "search":
        page = <Search key={`${key}:${internal.query}`} settings={settings} tab={tab} />;
        break;
    }
  }

  return (
    <div
      className="window"
      onContextMenu={(e) => {
        const target = e.target as HTMLElement;
        if (!target.closest("input, textarea, .selectable")) e.preventDefault();
      }}
    >
      <header className="chrome" ref={chrome}>
        <div
          className="titlebar"
          onPointerDown={(event) => startDrag(event)}
          onDoubleClick={(event) => {
            // A double click on empty title-bar space maximises, as on Windows.
            if (isBackground(event.target as HTMLElement)) run({ type: "toggleMaximize" });
          }}
        >
          <WindowControls snapshot={snapshot} side="left" />
          {!settings.verticalTabs && <TabStrip snapshot={snapshot} overlay={overlay} onEditGroup={editGroup} />}
          <div className="drag-space" />
          {snapshot.window.private && (
            <span className="private-badge">
              <Icon name="incognito" size={14} />
              Private
            </span>
          )}
          <WindowControls snapshot={snapshot} side="right" />
        </div>
        <Toolbar snapshot={snapshot} tab={tab} overlay={overlay} address={address} onBookmark={bookmarkActive} />
        {settings.showBookmarksBar && (
          <BookmarksBar folder={bar} tab={tab} snapshot={snapshot} overlay={overlay} />
        )}
        {tab && findTab === tab.id && !internal && (
          <FindBar
            key={tab.id}
            tab={tab}
            snapshot={snapshot}
            initial={lastFind.current}
            focusKey={findKey}
            onText={(text) => (lastFind.current = text)}
            onClose={closeFind}
          />
        )}
        {snapshot.prompt && <PermissionBar key={snapshot.prompt.request} prompt={snapshot.prompt} />}
      </header>
      <div className={`content${settings.verticalTabs ? " with-vertical-tabs" : ""}`} ref={vertical}>
        {settings.verticalTabs && <VerticalTabs snapshot={snapshot} overlay={overlay} onEditGroup={editGroup} />}
        <main className="page">{page}</main>
      </div>
    </div>
  );
}
