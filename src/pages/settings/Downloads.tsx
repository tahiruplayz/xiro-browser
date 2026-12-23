import { Group, Row, Toggle, type SectionProps } from "./controls";

export function DownloadSettings({ settings, defaultDownloadDir, patch, send }: SectionProps) {
  return (
    <Group title="Downloads">
      <Row label="Save files to" detail={settings.downloadDir || defaultDownloadDir || "Your Downloads folder"}>
        <div className="row-actions">
          <button className="button" onClick={() => send({ type: "chooseDownloadFolder" })}>
            Change…
          </button>
          {settings.downloadDir && (
            <button className="button" onClick={() => patch({ downloadDir: "" })}>
              Use default
            </button>
          )}
        </div>
      </Row>
      <Toggle
        label="Ask where to save each file"
        checked={settings.askDownloadLocation}
        onChange={(askDownloadLocation) => patch({ askDownloadLocation })}
      />
    </Group>
  );
}
