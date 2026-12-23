import { Logo } from "../../icons";
import { useQuery } from "../useQuery";
import { Group, Row, type SectionProps } from "./controls";

export function About({ snapshot }: SectionProps) {
  const [about] = useQuery({ type: "about" }, snapshot.engine.state);
  const engine = about?.engine;

  return (
    <>
      <div className="about-brand">
        <Logo size={48} />
        <div>
          <h2>XIRO Browser</h2>
          <p>Browse beyond ordinary.</p>
        </div>
      </div>
      <Group>
        <Row label="Version">
          <span className="selectable">{about?.version}</span>
        </Row>
        <Row label="Web engine" detail="Microsoft Edge WebView2 Runtime, updated by Windows">
          <span className="selectable">
            {engine?.state === "ready" ? engine.runtimeVersion : engine?.state === "failed" ? engine.message : "Starting…"}
          </span>
        </Row>
        <Row label="Data folder" detail={<span className="selectable">{about?.dataDir}</span>} />
      </Group>
    </>
  );
}
