import { useState, type FormEvent } from "react";
import { run } from "../api";
import type { FolderOption } from "../types";
import { choose } from "./choose";

interface Props {
  /** 0 creates a folder. */
  id: number;
  title: string;
  url: string;
  parent: number;
  created: boolean;
  folders: FolderOption[];
}

export function BookmarkEditor({ id, title: initialTitle, url, parent: initialParent, created, folders }: Props) {
  const [title, setTitle] = useState(initialTitle);
  const [parent, setParent] = useState(initialParent);
  const folder = id === 0;

  const save = (event: FormEvent) => {
    event.preventDefault();
    const c = folder
      ? ({ type: "addFolder", parent, title } as const)
      : ({ type: "saveBookmark", id, title, url, parent } as const);
    choose(c).catch((e) => run({ type: "toChrome", event: { kind: "error", message: String(e) } }));
  };

  return (
    <form className="panel" onSubmit={save}>
      <h2>{folder ? "New folder" : created ? "Bookmark added" : "Edit bookmark"}</h2>
      <label className="field">
        <span>Name</span>
        <input
          className="text-input"
          value={title}
          autoFocus
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => setTitle(e.target.value)}
        />
      </label>
      <label className="field">
        <span>Folder</span>
        <select className="text-input" value={parent} onChange={(e) => setParent(Number(e.target.value))}>
          {folders.map((f) => (
            <option key={f.id} value={f.id}>
              {f.label}
            </option>
          ))}
        </select>
      </label>
      <div className="actions">
        {!folder && (
          <button type="button" className="button danger" onClick={() => void choose({ type: "deleteBookmark", id })}>
            Remove
          </button>
        )}
        <span className="spacer" />
        {folder && (
          <button type="button" className="button" onClick={() => run({ type: "hideOverlay" })}>
            Cancel
          </button>
        )}
        <button type="submit" className="button primary">
          {folder ? "Create" : "Done"}
        </button>
      </div>
    </form>
  );
}
