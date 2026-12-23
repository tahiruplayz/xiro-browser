import { useState, type DragEvent, type FormEvent } from "react";
import { command, run } from "../api";
import { SiteIcon } from "../chrome/Bars";
import { Icon } from "../icons";
import type { BookmarkNode, Command, Snapshot, Tab } from "../types";
import { hostOf } from "../util";
import { useQuery } from "./useQuery";

const DRAG_TYPE = "application/x-xiro-bookmark";

function flatten(nodes: BookmarkNode[], out: BookmarkNode[] = []): BookmarkNode[] {
  for (const node of nodes) {
    out.push(node);
    flatten(node.children, out);
  }
  return out;
}

interface Editing {
  /** 0 for a new item. */
  id: number;
  folder: boolean;
  title: string;
  url: string;
}

interface Props {
  snapshot: Snapshot;
  tab: Tab;
  onError: (message: string) => void;
}

export function Bookmarks({ snapshot, tab, onError }: Props) {
  const [tree] = useQuery({ type: "bookmarks" }, snapshot.versions.bookmarks);
  const [folderId, setFolderId] = useState(1);
  const [search, setSearch] = useState("");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [dropTarget, setDropTarget] = useState<number | null>(null);

  const all = flatten(tree ?? []);
  const folder = all.find((n) => n.id === folderId && n.folder) ?? tree?.[0];
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const items =
    words.length > 0
      ? all.filter((n) => !n.folder && words.every((w) => `${n.title} ${n.url}`.toLowerCase().includes(w)))
      : (folder?.children ?? []);

  const send = (c: Command) => command(c).catch((e) => onError(String(e)));

  const save = (event: FormEvent) => {
    event.preventDefault();
    if (!editing || !folder) return;
    const { id, title, url } = editing;
    if (id !== 0) {
      const node = all.find((n) => n.id === id);
      send({ type: "saveBookmark", id, title, url: editing.folder ? undefined : url, parent: node?.parent ?? folder.id });
    } else if (editing.folder) {
      send({ type: "addFolder", parent: folder.id, title });
    } else {
      send({ type: "addBookmark", parent: folder.id, title, url });
    }
    setEditing(null);
  };

  const open = (node: BookmarkNode, background: boolean) => {
    if (node.folder) {
      setFolderId(node.id);
      setSearch("");
    } else if (node.url) {
      if (background) run({ type: "open", url: node.url, disposition: "backgroundTab" });
      else run({ type: "navigate", id: tab.id, input: node.url });
    }
  };

  const drop = (event: DragEvent, parent: number, index?: number) => {
    event.preventDefault();
    event.stopPropagation();
    setDropTarget(null);
    const id = Number(event.dataTransfer.getData(DRAG_TYPE));
    const node = all.find((n) => n.id === id);
    if (!node || id === parent) return;
    let at = index;
    // The position counts after the item has left its old place.
    if (at !== undefined && node.parent === parent) {
      const from = folder?.children.findIndex((n) => n.id === id) ?? -1;
      if (from >= 0 && from < at) at -= 1;
    }
    send({ type: "moveBookmark", id, parent, index: at });
  };

  const allow = (event: DragEvent) => {
    if (event.dataTransfer.types.includes(DRAG_TYPE)) event.preventDefault();
  };

  const tree_ = (nodes: BookmarkNode[], depth: number) =>
    nodes
      .filter((n) => n.folder)
      .map((n) => (
        <div key={n.id}>
          <button
            className={`folder-link${folder?.id === n.id && !search ? " current" : ""}${dropTarget === n.id ? " drop" : ""}`}
            style={{ paddingLeft: 10 + depth * 16 }}
            onClick={() => open(n, false)}
            onDragOver={(e) => {
              allow(e);
              setDropTarget(n.id);
            }}
            onDragLeave={() => setDropTarget(null)}
            onDrop={(e) => drop(e, n.id)}
          >
            <Icon name="folder" size={15} />
            <span>{n.title}</span>
          </button>
          {tree_(n.children, depth + 1)}
        </div>
      ));

  const form = editing && (
    <form className="card edit-form" onSubmit={save}>
      <input
        className="text-input"
        aria-label="Name"
        placeholder="Name"
        autoFocus
        value={editing.title}
        onChange={(e) => setEditing({ ...editing, title: e.target.value })}
        onKeyDown={(e) => e.key === "Escape" && setEditing(null)}
      />
      {!editing.folder && (
        <input
          className="text-input url"
          aria-label="Address"
          placeholder="Address"
          value={editing.url}
          onChange={(e) => setEditing({ ...editing, url: e.target.value })}
          onKeyDown={(e) => e.key === "Escape" && setEditing(null)}
        />
      )}
      <button className="button primary" type="submit" disabled={!editing.folder && !editing.url.trim()}>
        Save
      </button>
      <button className="button" type="button" onClick={() => setEditing(null)}>
        Cancel
      </button>
    </form>
  );

  return (
    <div className="page-split">
      <nav className="page-side" aria-label="Folders">
        <h1>Bookmarks</h1>
        {tree_(tree ?? [], 0)}
      </nav>
      <div className="page-column">
        <header className="page-header">
          <input
            className="text-input search-input"
            type="search"
            aria-label="Search bookmarks"
            placeholder="Search bookmarks"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <button className="button" onClick={() => setEditing({ id: 0, folder: false, title: "", url: "" })}>
            Add bookmark
          </button>
          <button className="button" onClick={() => setEditing({ id: 0, folder: true, title: "", url: "" })}>
            New folder
          </button>
          <button className="button" onClick={() => run({ type: "importBookmarks" })}>
            Import…
          </button>
          <button className="button" onClick={() => run({ type: "exportBookmarks" })}>
            Export…
          </button>
        </header>
        <h2 className="day">{search ? "Search results" : folder?.title}</h2>
        {editing?.id === 0 && form}
        {tree && items.length === 0 && !editing && (
          <p className="empty">{search ? "No bookmarks match your search." : "This folder is empty."}</p>
        )}
        <ul
          className="list"
          onDragOver={allow}
          onDrop={(e) => !search && folder && drop(e, folder.id)}
        >
          {items.map((node, index) =>
            editing?.id === node.id ? (
              <li key={node.id}>{form}</li>
            ) : (
              <li key={node.id}>
                <div
                  className={`row bookmark-row${dropTarget === node.id ? " drop" : ""}`}
                  draggable={!search}
                  onDragStart={(e) => {
                    e.dataTransfer.setData(DRAG_TYPE, String(node.id));
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  onDragOver={(e) => {
                    allow(e);
                    setDropTarget(node.id);
                  }}
                  onDragLeave={() => setDropTarget(null)}
                  onDrop={(e) => {
                    if (search || !folder) return;
                    if (node.folder) {
                      drop(e, node.id);
                      return;
                    }
                    const rect = e.currentTarget.getBoundingClientRect();
                    drop(e, folder.id, e.clientY > rect.y + rect.height / 2 ? index + 1 : index);
                  }}
                >
                  {node.folder ? <Icon name="folder" /> : <SiteIcon url={node.url ?? ""} />}
                  <button
                    className="row-title"
                    title={node.url ?? node.title}
                    onClick={(e) => open(node, e.ctrlKey)}
                    onAuxClick={(e) => e.button === 1 && !node.folder && open(node, true)}
                  >
                    {node.title || node.url}
                  </button>
                  <span className="row-detail">
                    {node.folder ? `${node.children.length} item${node.children.length === 1 ? "" : "s"}` : hostOf(node.url ?? "")}
                  </span>
                  <button
                    className="icon-button small"
                    aria-label="Edit"
                    title="Edit"
                    onClick={() =>
                      setEditing({ id: node.id, folder: node.folder, title: node.title, url: node.url ?? "" })
                    }
                  >
                    <Icon name="edit" size={13} />
                  </button>
                  <button
                    className="icon-button small"
                    aria-label="Delete"
                    title={node.folder ? "Delete folder and its bookmarks" : "Delete"}
                    onClick={() => send({ type: "deleteBookmark", id: node.id })}
                  >
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              </li>
            ),
          )}
        </ul>
      </div>
    </div>
  );
}
