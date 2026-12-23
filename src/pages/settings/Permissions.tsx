import type { PermissionKind } from "../../types";
import { PERMISSION_LABELS } from "../../util";
import { useQuery } from "../useQuery";
import { Group, Row, Select, type SectionProps } from "./controls";

const KINDS = Object.keys(PERMISSION_LABELS).filter((k) => k !== "other") as PermissionKind[];

export function Permissions({ snapshot, settings, patch, send }: SectionProps) {
  const [info] = useQuery({ type: "permissions" }, snapshot.versions.permissions);

  return (
    <>
      <Group title="Defaults">
        {KINDS.map((kind) => (
          <Select<"ask" | "block">
            key={kind}
            label={PERMISSION_LABELS[kind]}
            value={settings.permissionDefaults[kind] ?? "ask"}
            options={[
              ["ask", "Ask first"],
              ["block", "Block"],
            ]}
            onChange={(value) => patch({ permissionDefaults: { ...settings.permissionDefaults, [kind]: value } })}
          />
        ))}
      </Group>
      <Group title="Sites">
        {info?.sites.length === 0 && <Row label="No site has been allowed or blocked yet." />}
        {info?.sites.map((site) => (
          <Row key={`${site.origin} ${site.kind}`} label={site.origin} detail={PERMISSION_LABELS[site.kind]}>
            <div className="row-actions">
              <select
                className="text-input"
                aria-label={`${PERMISSION_LABELS[site.kind]} for ${site.origin}`}
                value={site.allow ? "allow" : "block"}
                onChange={(e) =>
                  send({ type: "setPermission", origin: site.origin, kind: site.kind, allow: e.target.value === "allow" })
                }
              >
                <option value="allow">Allow</option>
                <option value="block">Block</option>
              </select>
              <button
                className="button"
                onClick={() => send({ type: "setPermission", origin: site.origin, kind: site.kind, allow: null })}
              >
                Reset
              </button>
            </div>
          </Row>
        ))}
      </Group>
    </>
  );
}
