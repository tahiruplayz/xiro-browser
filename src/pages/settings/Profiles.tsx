import { useEffect, useState, type FormEvent } from "react";
import { useQuery } from "../useQuery";
import { Group, Row, type SectionProps } from "./controls";

function ColorPicker({ colors, value, onChange }: { colors: string[]; value: string; onChange: (c: string) => void }) {
  return (
    <div className="colors" role="radiogroup" aria-label="Profile colour">
      {colors.map((c) => (
        <button
          key={c}
          type="button"
          role="radio"
          aria-checked={c === value}
          aria-label={c}
          style={{ background: c }}
          onClick={() => onChange(c)}
        />
      ))}
    </div>
  );
}

export function Profiles({ snapshot, send }: SectionProps) {
  const [info, reload] = useQuery({ type: "profiles" }, snapshot.versions.profiles);
  const [name, setName] = useState("");
  const [color, setColor] = useState("");
  const [editing, setEditing] = useState<{ id: string; name: string; color: string } | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  useEffect(() => {
    if (info && !color) setColor(info.colors[1] ?? info.colors[0]);
  }, [info, color]);

  const create = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    send({ type: "createProfile", name: name.trim(), color }).then(reload);
    setName("");
  };

  return (
    <>
      <Group title="Your profiles">
        {info?.profiles.map((profile) =>
          editing?.id === profile.id ? (
            <form
              key={profile.id}
              className="setting block"
              onSubmit={(e) => {
                e.preventDefault();
                send({ type: "updateProfile", ...editing }).then(reload);
                setEditing(null);
              }}
            >
              <input
                className="text-input"
                aria-label="Profile name"
                value={editing.name}
                autoFocus
                maxLength={40}
                onChange={(e) => setEditing({ ...editing, name: e.target.value })}
              />
              <ColorPicker colors={info.colors} value={editing.color} onChange={(c) => setEditing({ ...editing, color: c })} />
              <div className="row-actions">
                <button type="submit" className="button primary" disabled={!editing.name.trim()}>
                  Save
                </button>
                <button type="button" className="button" onClick={() => setEditing(null)}>
                  Cancel
                </button>
              </div>
            </form>
          ) : (
            <Row
              key={profile.id}
              label={
                <span className="profile-name">
                  <span className="avatar" style={{ background: profile.color }}>
                    {profile.name.slice(0, 1)}
                  </span>
                  {profile.name}
                </span>
              }
              detail={
                profile.id === info.current
                  ? "Used by this window"
                  : confirming === profile.id
                    ? "Deleting removes its history, bookmarks and cookies."
                    : undefined
              }
            >
              <div className="row-actions">
                {profile.id !== info.current && (
                  <button className="button" onClick={() => send({ type: "openProfile", id: profile.id })}>
                    Open
                  </button>
                )}
                <button className="button" onClick={() => setEditing({ ...profile })}>
                  Edit
                </button>
                {profile.id !== info.defaultId && profile.id !== info.current && (
                  <button
                    className="button danger"
                    onClick={() => {
                      if (confirming !== profile.id) {
                        setConfirming(profile.id);
                        return;
                      }
                      setConfirming(null);
                      send({ type: "deleteProfile", id: profile.id }).then(reload);
                    }}
                  >
                    {confirming === profile.id ? "Delete profile" : "Delete"}
                  </button>
                )}
              </div>
            </Row>
          ),
        )}
      </Group>
      <Group title="Add a profile">
        <form className="setting block" onSubmit={create}>
          <input
            className="text-input"
            aria-label="New profile name"
            placeholder="Name, for example Work"
            value={name}
            maxLength={40}
            onChange={(e) => setName(e.target.value)}
          />
          {info && <ColorPicker colors={info.colors} value={color} onChange={setColor} />}
          <div className="row-actions">
            <button type="submit" className="button primary" disabled={!name.trim()}>
              Create profile
            </button>
          </div>
        </form>
      </Group>
    </>
  );
}
