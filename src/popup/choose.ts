import { command } from "../api";
import type { Command } from "../types";

/** Closes the popup, then runs a command (so focus ends where it leads). */
export async function choose<T = null>(c: Command): Promise<T> {
  await command({ type: "hideOverlay" });
  return command<T>(c);
}
