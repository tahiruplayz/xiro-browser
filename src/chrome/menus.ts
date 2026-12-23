// Contents of XIRO's menus. Each item carries the command it runs.

import type { BookmarkNode, Command, MenuItem, ProfilesInfo, Snapshot, Tab, TabId } from "../types";
import { GROUP_COLORS } from "../types";
import { parseInternal } from "../util";

/** Shows a XIRO page, reusing an open copy of it or an empty new tab. */
export function openPage(snapshot: Snapshot, url: string): Command {
  const wanted = parseInternal(url);
  const open = snapshot.tabs.find((t) => {
    const page = parseInternal(t.url);
    return page && wanted && page.page === wanted.page && page.page !== "newtab";
  });
  if (open && open.url === url) return { type: "activateTab", id: open.id };
  const active = snapshot.tabs.find((t) => t.id === snapshot.active);
  if (open) return { type: "navigate", id: open.id, input: url };
  if (active && parseInternal(active.url)?.page === "newtab") return { type: "navigate", id: active.id, input: url };
  return { type: "open", url, disposition: "newTab" };
}

export function tabMenu(snapshot: Snapshot, tab: Tab): MenuItem[] {
  const id = tab.id;
  const index = snapshot.tabs.findIndex((t) => t.id === id);
  const internal = !!parseInternal(tab.url);
  const items: MenuItem[] = [
    { label: "New tab", icon: "plus", shortcut: "Ctrl+T", command: { type: "newTab" } },
    { type: "separator" },
    { label: "Reload", icon: "reload", shortcut: "Ctrl+R", command: { type: "reload", id }, disabled: internal },
    { label: "Duplicate", icon: "copy", command: { type: "duplicateTab", id } },
    { label: tab.pinned ? "Unpin" : "Pin", icon: "pin", command: { type: "pinTab", id, pinned: !tab.pinned } },
    {
      label: tab.muted ? "Unmute tab" : "Mute tab",
      icon: tab.muted ? "volume" : "mute",
      shortcut: "Ctrl+M",
      command: { type: "muteTab", id, muted: !tab.muted },
      disabled: internal,
    },
    {
      label: "Move to new window",
      icon: "window",
      command: { type: "moveTabToNewWindow", id },
      disabled: snapshot.tabs.length < 2,
    },
    { type: "separator" },
  ];
  if (!tab.pinned) {
    items.push({ label: "Add to new group", command: { type: "groupTab", id }, event: { kind: "editGroup" } });
    for (const group of snapshot.groups.filter((g) => g.id !== tab.group)) {
      items.push({
        label: `Add to “${group.name || "Unnamed group"}”`,
        swatch: GROUP_COLORS[group.color],
        command: { type: "groupTab", id, group: group.id },
      });
    }
    if (tab.group !== null) items.push({ label: "Remove from group", command: { type: "ungroupTab", id } });
    items.push({ type: "separator" });
  }
  items.push(
    { label: "Close tab", icon: "close", shortcut: "Ctrl+W", command: { type: "closeTab", id } },
    { label: "Close other tabs", command: { type: "closeOtherTabs", id }, disabled: snapshot.tabs.length < 2 },
    {
      label: "Close tabs to the right",
      command: { type: "closeTabsToRight", id },
      disabled: index >= snapshot.tabs.length - 1,
    },
    { label: "Reopen closed tab", icon: "history", shortcut: "Ctrl+Shift+T", command: { type: "reopenClosed" } },
  );
  return items;
}

export function mainMenu(snapshot: Snapshot, tab: Tab | undefined): MenuItem[] {
  const id: TabId = tab?.id ?? 0;
  const web = !!tab && !parseInternal(tab.url);
  return [
    { label: "New tab", icon: "plus", shortcut: "Ctrl+T", command: { type: "newTab" } },
    { label: "New window", icon: "window", shortcut: "Ctrl+N", command: { type: "newWindow" } },
    {
      label: "New private window",
      icon: "incognito",
      shortcut: "Ctrl+Shift+N",
      command: { type: "newWindow", private: true },
    },
    { type: "separator" },
    { label: "Bookmarks", icon: "bookmark", shortcut: "Ctrl+Shift+O", command: openPage(snapshot, "xiro://bookmarks") },
    { label: "History", icon: "history", shortcut: "Ctrl+H", command: openPage(snapshot, "xiro://history") },
    { label: "Downloads", icon: "download", shortcut: "Ctrl+J", command: openPage(snapshot, "xiro://downloads") },
    {
      label: "Reopen closed tab",
      icon: "retry",
      shortcut: "Ctrl+Shift+T",
      command: { type: "reopenClosed" },
      disabled: snapshot.window.private,
    },
    { type: "separator" },
    { type: "zoom", tab: id, zoom: tab?.zoom ?? 1, disabled: !web },
    { label: "Full screen", icon: "expand", shortcut: "F11", command: { type: "toggleFullscreen" } },
    { type: "separator" },
    { label: "Find in page…", icon: "find", shortcut: "Ctrl+F", event: { kind: "find" }, disabled: !web },
    { label: "Print…", icon: "print", shortcut: "Ctrl+P", command: { type: "print", id }, disabled: !web },
    { label: "Developer tools", icon: "code", shortcut: "F12", command: { type: "devTools", id }, disabled: !web },
    { type: "separator" },
    {
      label: "Clear browsing data…",
      icon: "trash",
      shortcut: "Ctrl+Shift+Del",
      command: openPage(snapshot, "xiro://settings/privacy"),
    },
    { label: "Settings", icon: "settings", shortcut: "Ctrl+,", command: openPage(snapshot, "xiro://settings") },
    { label: "About XIRO", icon: "info", command: openPage(snapshot, "xiro://settings/about") },
  ];
}

export function profileMenu(info: ProfilesInfo, snapshot: Snapshot): MenuItem[] {
  if (snapshot.window.private) {
    return [
      { type: "header", label: "Private window", detail: "History and cookies are forgotten when it closes." },
      { type: "separator" },
      { label: "New private window", icon: "incognito", command: { type: "newWindow", private: true } },
      { label: "Close this window", icon: "close", command: { type: "closeWindow" } },
    ];
  }
  const current = info.profiles.find((p) => p.id === info.current);
  return [
    { type: "header", label: current?.name ?? "Profile", detail: "Your XIRO profile" },
    { type: "separator" },
    ...info.profiles.map(
      (p): MenuItem => ({
        label: p.name,
        swatch: p.color,
        checked: p.id === info.current,
        command: { type: "openProfile", id: p.id },
      }),
    ),
    { type: "separator" },
    { label: "New private window", icon: "incognito", command: { type: "newWindow", private: true } },
    { label: "Manage profiles", icon: "settings", command: openPage(snapshot, "xiro://settings/profiles") },
  ];
}

/** The bookmarks of a folder; folders open in place of the menu. */
export function folderMenu(folder: BookmarkNode, tab: Tab | undefined): MenuItem[] {
  const items: MenuItem[] = folder.children.map((node): MenuItem =>
    node.folder
      ? { label: `${node.title}  ›`, icon: "folder", event: { kind: "openFolder", id: node.id } }
      : {
          label: node.title || node.url || "",
          icon: "globe",
          command: tab
            ? { type: "navigate", id: tab.id, input: node.url ?? "" }
            : { type: "open", url: node.url ?? "", disposition: "newTab" },
        },
  );
  if (items.length === 0) items.push({ label: "(empty folder)", disabled: true });
  items.push(
    { type: "separator" },
    {
      label: "Open all",
      command: { type: "openBookmarkFolder", id: folder.id },
      disabled: !folder.children.some((n) => n.url),
    },
  );
  return items;
}

export function bookmarkMenu(node: BookmarkNode, snapshot: Snapshot): MenuItem[] {
  const open: MenuItem[] = node.folder
    ? [
        { label: "Open all", command: { type: "openBookmarkFolder", id: node.id } },
        { label: "Open all in new window", command: { type: "openBookmarkFolder", id: node.id, newWindow: true } },
      ]
    : [
        { label: "Open in new tab", command: { type: "open", url: node.url ?? "", disposition: "newTab" } },
        { label: "Open in new window", command: { type: "open", url: node.url ?? "", disposition: "newWindow" } },
        {
          label: "Open in private window",
          icon: "incognito",
          command: { type: "open", url: node.url ?? "", disposition: "privateWindow" },
        },
      ];
  return [
    ...open,
    { type: "separator" },
    { label: "Edit…", icon: "edit", event: { kind: "editBookmark", id: node.id } },
    { label: "Delete", icon: "trash", danger: true, command: { type: "deleteBookmark", id: node.id } },
    { type: "separator" },
    ...barMenu(snapshot),
  ];
}

export function barMenu(snapshot: Snapshot): MenuItem[] {
  return [
    { label: "Bookmark this page", icon: "star", event: { kind: "bookmarkPage" } },
    { label: "Add folder", icon: "folder", event: { kind: "addFolder", parent: 1 } },
    { label: "Bookmark manager", icon: "bookmark", command: openPage(snapshot, "xiro://bookmarks") },
    {
      label: "Hide bookmarks bar",
      shortcut: "Ctrl+Shift+B",
      command: { type: "updateSettings", patch: { showBookmarksBar: false } },
    },
  ];
}
