import { useState } from "react";
import type { ClearWhat, Settings, TimeRange } from "../../types";
import { Group, Row, Select, Toggle, type SectionProps } from "./controls";

const KINDS: [keyof ClearWhat, string, string][] = [
  ["history", "Browsing history", "Pages and addresses you visited"],
  ["cookies", "Cookies and site data", "Signs you out of most sites"],
  ["cache", "Cached images and files", "Frees disk space"],
  ["downloads", "Download list", "Downloaded files are kept"],
  ["passwords", "Saved passwords", ""],
  ["autofill", "Autofill form data", ""],
  ["permissions", "Site permissions", ""],
];

export function Privacy({ settings, patch, send, onError }: SectionProps) {
  const [what, setWhat] = useState<Partial<ClearWhat>>({ history: true, cookies: true, cache: true });
  const [range, setRange] = useState<TimeRange>("hour");
  const [busy, setBusy] = useState(false);

  const clear = () => {
    setBusy(true);
    send({ type: "clearData", what, range })
      .catch((e) => onError(String(e)))
      .finally(() => setBusy(false));
  };

  return (
    <>
      <Group title="Clear browsing data">
        <Select<TimeRange>
          label="Time range"
          value={range}
          options={[
            ["hour", "Last hour"],
            ["day", "Last 24 hours"],
            ["week", "Last 7 days"],
            ["month", "Last 4 weeks"],
            ["all", "All time"],
          ]}
          onChange={setRange}
        />
        {KINDS.map(([kind, label, detail]) => (
          <label key={kind} className="setting checkbox">
            <input type="checkbox" checked={!!what[kind]} onChange={(e) => setWhat({ ...what, [kind]: e.target.checked })} />
            <div className="setting-text">
              <span>{label}</span>
              {detail && <small>{detail}</small>}
            </div>
          </label>
        ))}
        <Row label="">
          <button className="button primary" disabled={busy || !Object.values(what).some(Boolean)} onClick={clear}>
            Clear data
          </button>
        </Row>
      </Group>
      <Group title="Security">
        <Toggle
          label="HTTPS only"
          detail="Upgrade to secure connections and ask before using an insecure one."
          checked={settings.httpsOnly}
          onChange={(httpsOnly) => patch({ httpsOnly })}
        />
        <Toggle
          label="Microsoft Defender SmartScreen"
          detail="Warns about dangerous sites and downloads. Addresses may be sent to Microsoft."
          checked={settings.smartscreen}
          onChange={(smartscreen) => patch({ smartscreen })}
        />
        <Select<Settings["trackingPrevention"]>
          label="Tracking prevention"
          detail="Blocks trackers from sites you haven't visited."
          value={settings.trackingPrevention}
          options={[
            ["off", "Off"],
            ["basic", "Basic"],
            ["balanced", "Balanced"],
            ["strict", "Strict"],
          ]}
          onChange={(trackingPrevention) => patch({ trackingPrevention })}
        />
        <Toggle
          label="Block popups"
          detail="Stops pages opening windows you didn't ask for."
          checked={settings.blockPopups}
          onChange={(blockPopups) => patch({ blockPopups })}
        />
      </Group>
      <Group title="Passwords and forms">
        <Toggle
          label="Offer to save passwords"
          detail="Stored on this computer by WebView2, encrypted with your Windows account."
          checked={settings.savePasswords}
          onChange={(savePasswords) => patch({ savePasswords })}
        />
        <Toggle label="Autofill forms" checked={settings.autofill} onChange={(autofill) => patch({ autofill })} />
      </Group>
    </>
  );
}
