import { Icon, type IconName } from "../../icons";
import type { Settings as SettingsType, Snapshot, Tab } from "../../types";
import { useQuery } from "../useQuery";
import { About } from "./About";
import { Appearance } from "./Appearance";
import { makeSend, type SectionProps } from "./controls";
import { DownloadSettings } from "./Downloads";
import { General } from "./General";
import { Performance } from "./Performance";
import { Permissions } from "./Permissions";
import { Privacy } from "./Privacy";
import { ImportData } from "./Import";
import { Profiles } from "./Profiles";
import { Search } from "./Search";
import { Shortcuts } from "./Shortcuts";
import "./settings.css";

const SECTIONS: [string, string, IconName, (props: SectionProps) => React.ReactNode][] = [
  ["general", "General", "settings", General],
  ["appearance", "Appearance", "sparkle", Appearance],
  ["search", "Search", "search", Search],
  ["privacy", "Privacy and security", "shield", Privacy],
  ["permissions", "Site permissions", "lock", Permissions],
  ["downloads", "Downloads", "download", DownloadSettings],
  ["performance", "Performance", "gauge", Performance],
  ["profiles", "Profiles", "user", Profiles],
  ["import", "Import browser data", "download", ImportData],
  ["shortcuts", "Keyboard shortcuts", "keyboard", Shortcuts],
  ["about", "About XIRO", "info", About],
];

interface Props {
  snapshot: Snapshot;
  tab: Tab;
  section: string | null;
  onError: (message: string) => void;
}

export function Settings({ snapshot, tab, section, onError }: Props) {
  const [info, reload] = useQuery({ type: "settings" }, snapshot.versions.settings);
  const current = SECTIONS.find((s) => s[0] === section) ?? SECTIONS[0];
  const [, title, , Section] = current;
  const send = makeSend(onError);

  const patch = (change: Partial<SettingsType>) => {
    send({ type: "updateSettings", patch: change }).then(reload);
  };

  return (
    <div className="page-split">
      <nav className="page-side" aria-label="Settings sections">
        <h1>Settings</h1>
        {SECTIONS.map(([id, label, icon]) => (
          <button
            key={id}
            className={`folder-link${id === current[0] ? " current" : ""}`}
            aria-current={id === current[0] ? "page" : undefined}
            onClick={() => send({ type: "navigate", id: tab.id, input: `xiro://settings/${id}` })}
          >
            <Icon name={icon} size={15} />
            <span>{label}</span>
          </button>
        ))}
      </nav>
      <div className="page-column settings" key={current[0]}>
        <h1>{title}</h1>
        {info && (
          <Section
            snapshot={snapshot}
            tab={tab}
            settings={info.settings}
            defaultDownloadDir={info.defaultDownloadDir}
            patch={patch}
            send={send}
            onError={onError}
          />
        )}
      </div>
    </div>
  );
}
