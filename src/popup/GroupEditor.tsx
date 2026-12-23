import { useState } from "react";
import { run } from "../api";
import { Icon } from "../icons";
import { GROUP_COLORS, type Group, type GroupColor } from "../types";
import { choose } from "./choose";

export function GroupEditor({ group }: { group: Group }) {
  const [name, setName] = useState(group.name);
  const [color, setColor] = useState(group.color);

  return (
    <form
      className="panel group-editor"
      onSubmit={(e) => {
        e.preventDefault();
        run({ type: "hideOverlay" });
      }}
    >
      <input
        className="text-input"
        aria-label="Group name"
        placeholder="Name this group"
        value={name}
        autoFocus
        maxLength={40}
        onChange={(e) => {
          setName(e.target.value);
          run({ type: "updateGroup", group: group.id, name: e.target.value });
        }}
      />
      <div className="colors" role="radiogroup" aria-label="Group colour">
        {(Object.keys(GROUP_COLORS) as GroupColor[]).map((c) => (
          <button
            key={c}
            type="button"
            role="radio"
            aria-checked={c === color}
            aria-label={c}
            title={c}
            style={{ background: GROUP_COLORS[c] }}
            onClick={() => {
              setColor(c);
              run({ type: "updateGroup", group: group.id, color: c });
            }}
          />
        ))}
      </div>
      <div className="separator" />
      <button type="button" className="menu-item" onClick={() => void choose({ type: "ungroup", group: group.id })}>
        <span className="menu-icon">
          <Icon name="window" size={15} />
        </span>
        <span className="menu-label">Ungroup</span>
      </button>
      <button type="button" className="menu-item" onClick={() => void choose({ type: "closeGroup", group: group.id })}>
        <span className="menu-icon">
          <Icon name="close" size={15} />
        </span>
        <span className="menu-label">Close group</span>
      </button>
    </form>
  );
}
