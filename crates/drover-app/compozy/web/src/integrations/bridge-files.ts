// The Files windows' honest word: the fleet indexes no file systems.
// Their Files app reads a project checkout their daemon indexes on its
// own machine (entries/content/find/search per workspace, worktree or
// session root). The fleet's desks are hosts in a room — no protocol
// verb reads arbitrary host files, and the worktrees door already says
// the desk's own word ("no repository is indexed"). Their vocabulary
// has a deterministic code for exactly this condition —
// `root_unavailable` — with dedicated renders in their chrome (the
// tree's unavailable state, find's and search's unavailable panes), so
// the honest refusal is a word their UI recognizes, not an error banner
// (the 696 law: a refusal their chrome cannot recognize is noise). A
// content read speaks their other deterministic word: `file_not_found`
// (nothing is stored here, so no path exists). Computer-scoped calls
// (`/c/{id}/api/...`, their per-computer daemon transport) reach the
// same doors under a transport label — ONE fleet answers every label
// (the 1062 law); the label never invents a per-computer file index.
import type { RouteCtx } from "./bridge-core";
import { json, report } from "./bridge-core";

/** Their refusal in their own envelope: `error` is the message word
 * their apiErrorMessage reads, `code` the deterministic word their
 * files code keys on (apiErrorCode). */
function filesRefusal(status: number, code: string, message: string): Response {
  return json(status, { error: message, code });
}

/** The files family under one root label, at both transports:
 * `/api/workspaces/{ws}/...` (the desk) and
 * `/c/{computer}/api/workspaces/{ws}/...` (a computer-scoped window). */
const FILES_DOOR =
  /^(?:\/c\/[^/]+)?\/api\/workspaces\/([^/]+)(?:\/sessions\/([^/]+))?\/files\/(entries|content|find|search)$/;
const NO_INDEX = "drover: the fleet keeps no file index — the desk's files live on their hosts";
const NO_FILE = "drover: nothing is stored here — the fleet keeps no file index";

export async function routeFiles(ctx: RouteCtx): Promise<Response | null> {
  const { method, path, key } = ctx;
  if (method !== "GET") return null;
  const door = FILES_DOOR.exec(path);
  if (door === null) return null;
  report(key, "mapped");
  // The root's file service is absent for every root label (workspace,
  // worktree, session, computer): their tree, find and search hooks all
  // render a dedicated unavailable state for this code.
  if (door[3] === "content") {
    return filesRefusal(404, "file_not_found", NO_FILE);
  }
  return filesRefusal(503, "root_unavailable", NO_INDEX);
}
