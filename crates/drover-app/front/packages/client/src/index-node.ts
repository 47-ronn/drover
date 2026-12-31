import { randomUUID } from "node:crypto";

import { drover as BrowserDrover } from "./client.js";
import { discover } from "./node-discovery.js";

export * from "./index.js";

/** Node, Bun, and Deno entry point with filesystem discovery. */
export class drover extends BrowserDrover {
  protected static override discovery = discover;
  protected override createPromptId = randomUUID;
}
