import { HttpResponse, type HttpHandler } from "msw";
import { droverApiMock } from "@/storybook/openapi-msw";

import type { SettingsMutationResult, SettingsUpdateApplyRequest } from "@/systems/settings";

import {
  settingsAppliedMutationFixture,
  settingsApplyRecordsFixture,
  settingsAutomationSectionFixture,
  settingsAttentionSectionFixture,
  settingsCmdPaletteSectionFixture,
  settingsGeneralSectionFixture,
  settingsHooksExtensionsSectionFixture,
  mcpAuthBeginFixture,
  mcpAuthStatusAuthenticatedFixture,
  mcpExtensionServerFixtures,
  mcpManagementServerFixtures,
  settingsMCPServerFixtures,
  settingsMCPServersCollectionFixture,
  settingsMarketplaceSectionFixture,
  settingsProviderUsageSectionFixture,
  settingsObservabilitySectionFixture,
  settingsProvidersCollectionFixture,
  settingsProviderFixtures,
  settingsReloadBlockedFixture,
  settingsRestartRequiredMutationFixture,
  settingsRestartResponseFixture,
  settingsRestartStatusFixture,
  settingsSkillsSectionFixture,
} from "./fixtures";
import { runtimeMCPInventoryFixture } from "./runtime-mcp-fixtures";
import {
  settingsHooksCollectionFixtureFor,
  settingsPersonaSectionFixtureFor,
} from "./layered-fixtures";
import {
  settingsWindowManagerDesktopIds,
  settingsWindowManagerSnapshotFixture,
  windowManagerEarlierLayoutResourceFixture,
  windowManagerLayoutDocumentFixture,
  windowManagerLayoutResourceFixture,
} from "./window-manager-fixtures";
import { windowManagerSettingsHandlers } from "./window-manager-settings-handlers";
import { rolesStatusFixture, settingsRolesSectionFixture } from "./roles-fixtures";
import { settingsUpdateStatusFixture } from "./settings-update-fixture";

function layoutDocumentForWorkspace(workspaceId: string) {
  return structuredClone({ ...windowManagerLayoutDocumentFixture, workspace_id: workspaceId });
}

function layoutResourceFor(workspaceId: string, id: string) {
  const record = structuredClone(windowManagerLayoutResourceFixture);
  record.id = id;
  record.scope = { kind: "workspace", id: workspaceId };
  record.spec.id = id;
  record.spec.document = layoutDocumentForWorkspace(workspaceId);
  return record;
}

function mutationResult(section: SettingsMutationResult["section"], restartRequired = false) {
  return {
    ...(restartRequired ? settingsRestartRequiredMutationFixture : settingsAppliedMutationFixture),
    section,
  };
}

function applyRecordsForUrl(request: Request) {
  const url = new URL(request.url);
  const status = url.searchParams.get("status");
  const actor = url.searchParams.get("actor");
  const limit = Number.parseInt(url.searchParams.get("limit") ?? "", 10);
  let entries = settingsApplyRecordsFixture.entries;

  if (status) {
    entries = entries.filter(record => record.status === status);
  }

  if (actor) {
    entries = entries.filter(record => record.actor === actor);
  }

  if (Number.isFinite(limit) && limit >= 0) {
    entries = entries.slice(0, limit);
  }

  return { entries };
}

function mcpAuthTarget(request: Request, serverName: string) {
  const url = new URL(request.url);
  const requestedScope = url.searchParams.get("scope");
  const scope =
    requestedScope === "workspace" || requestedScope === "profile" ? requestedScope : "user";
  const workspaceId = url.searchParams.get("workspace_id")?.trim();
  const profile = url.searchParams.get("profile")?.trim();
  return {
    server_name: serverName,
    owner: url.searchParams.get("owner")?.trim() || "manual",
    scope,
    ...(scope !== "user" && workspaceId ? { workspace_id: workspaceId } : {}),
    ...(scope === "profile" && profile ? { profile } : {}),
  };
}

function settingsHooksTarget(request: Request) {
  const url = new URL(request.url);
  const scope = url.searchParams.get("scope");
  const profile = url.searchParams.get("profile")?.trim();
  const workspaceId = url.searchParams.get("workspace_id")?.trim();

  if (scope === "profile" && profile) {
    return settingsHooksCollectionFixtureFor({
      scope: "profile",
      profile,
      ...(workspaceId ? { workspace_id: workspaceId } : {}),
    });
  }
  if (scope === "workspace" && workspaceId) {
    return settingsHooksCollectionFixtureFor({ scope: "workspace", workspace_id: workspaceId });
  }
  return settingsHooksCollectionFixtureFor({ scope: "user" });
}

function settingsPersonaTarget(request: Request) {
  const url = new URL(request.url);
  const scope = url.searchParams.get("scope");
  const profile = url.searchParams.get("profile")?.trim();
  const workspaceId = url.searchParams.get("workspace_id")?.trim();

  if (scope === "profile" && profile) {
    return settingsPersonaSectionFixtureFor({
      scope: "profile",
      profile,
      ...(workspaceId ? { workspace_id: workspaceId } : {}),
    });
  }
  if (scope === "workspace" && workspaceId) {
    return settingsPersonaSectionFixtureFor({ scope: "workspace", workspace_id: workspaceId });
  }
  return settingsPersonaSectionFixtureFor({ scope: "user" });
}

export const handlers: HttpHandler[] = [
  droverApiMock.get("/api/notifications/attention", () =>
    HttpResponse.json({
      snapshot: "story-empty-notifications",
      total: 0,
      needs_you: 0,
      finished: 0,
      items: [],
    })
  ),
  droverApiMock.post(
    "/api/notifications/attention/acknowledge",
    () => new HttpResponse(null, { status: 204 })
  ),
  droverApiMock.get("/api/settings/general", () =>
    HttpResponse.json(settingsGeneralSectionFixture)
  ),
  droverApiMock.patch("/api/settings/general", () =>
    HttpResponse.json(mutationResult("general", true))
  ),
  droverApiMock.get("/api/settings/persona", ({ request }) =>
    HttpResponse.json(settingsPersonaTarget(request))
  ),
  droverApiMock.get("/api/settings/update", () => HttpResponse.json(settingsUpdateStatusFixture)),
  // Apply acknowledges acquisition only; the GET above stays the terminal truth.
  droverApiMock.post("/api/settings/update/apply", async ({ request }) => {
    const body = (await request.json()) as SettingsUpdateApplyRequest;
    return HttpResponse.json({
      targets: body.targets,
      status: "accepted",
      operation_id: "op-storybook",
      message: "Started the requested updates.",
      holder: null,
    });
  }),
  droverApiMock.post("/api/settings/update/cancel", () =>
    HttpResponse.json({
      status: "canceled",
      operation_id: "op-storybook",
      message: "Canceled dormant update operation; the update channel is free.",
      holder: null,
    })
  ),

  droverApiMock.get("/api/roles", () => HttpResponse.json(rolesStatusFixture)),
  droverApiMock.get("/api/settings/roles", () => HttpResponse.json(settingsRolesSectionFixture)),
  droverApiMock.patch("/api/settings/roles", () => HttpResponse.json(mutationResult("roles"))),

  droverApiMock.get("/api/settings/skills", () => HttpResponse.json(settingsSkillsSectionFixture)),
  droverApiMock.patch("/api/settings/skills", () =>
    HttpResponse.json({
      ...settingsSkillsSectionFixture,
      ...settingsRestartRequiredMutationFixture,
      section: "skills",
    })
  ),

  droverApiMock.get("/api/settings/automation", () =>
    HttpResponse.json(settingsAutomationSectionFixture)
  ),
  droverApiMock.patch("/api/settings/automation", () =>
    HttpResponse.json(mutationResult("automation", true))
  ),

  droverApiMock.get("/api/settings/marketplace", () =>
    HttpResponse.json(settingsMarketplaceSectionFixture)
  ),
  droverApiMock.patch("/api/settings/marketplace", () =>
    HttpResponse.json(mutationResult("marketplace"))
  ),

  droverApiMock.get("/api/settings/provider-usage", () =>
    HttpResponse.json(settingsProviderUsageSectionFixture)
  ),
  droverApiMock.patch("/api/settings/provider-usage", () =>
    HttpResponse.json(mutationResult("provider-usage"))
  ),

  droverApiMock.get("/api/settings/attention", () =>
    HttpResponse.json(settingsAttentionSectionFixture)
  ),
  droverApiMock.patch("/api/settings/attention", () =>
    HttpResponse.json(mutationResult("attention"))
  ),

  // Both scopes answer from one fixture: which scope was asked for is the
  // caller's contract, and the stories exercise the switch, not the daemon's
  // per-scope storage.
  droverApiMock.get("/api/settings/cmd-palette", () =>
    HttpResponse.json(settingsCmdPaletteSectionFixture)
  ),
  droverApiMock.patch("/api/settings/cmd-palette", () =>
    HttpResponse.json(settingsCmdPaletteSectionFixture)
  ),

  ...windowManagerSettingsHandlers,

  droverApiMock.get("/api/workspaces/{workspace_id}/window-manager/layout", ({ params }) =>
    HttpResponse.json(layoutDocumentForWorkspace(String(params.workspace_id)))
  ),
  droverApiMock.put("/api/workspaces/{workspace_id}/window-manager/layout", ({ params }) =>
    HttpResponse.json({
      snapshot: {
        ...settingsWindowManagerSnapshotFixture,
        workspace_id: String(params.workspace_id),
        revision: settingsWindowManagerSnapshotFixture.revision + 1,
      },
      applied: true,
      changes: {},
      diagnostics: [],
      deprecations: [],
    })
  ),
  droverApiMock.post(
    "/api/workspaces/{workspace_id}/window-manager/layout/validate",
    ({ params }) =>
      HttpResponse.json({
        workspace_id: String(params.workspace_id),
        valid: true,
        diagnostics: [],
        // The canonical version 6 form of the input; the mock answers with the exported layout.
        document: {
          ...windowManagerLayoutDocumentFixture,
          workspace_id: String(params.workspace_id),
        },
      })
  ),
  droverApiMock.post("/api/workspaces/{workspace_id}/window-manager/preview", ({ params }) =>
    HttpResponse.json({
      snapshot: {
        ...settingsWindowManagerSnapshotFixture,
        workspace_id: String(params.workspace_id),
      },
      changed: true,
      changes: {
        desktop_ids: [settingsWindowManagerDesktopIds.build],
        tab_ids: ["tab-main"],
        node_ids: ["split-main"],
        window_ids: [],
      },
      diagnostics: [],
      deprecations: [],
    })
  ),
  droverApiMock.get(
    "/api/workspaces/{workspace_id}/window-manager/layout-profiles",
    ({ params }) => {
      const workspaceId = String(params.workspace_id);
      return HttpResponse.json({
        records: [
          windowManagerEarlierLayoutResourceFixture,
          layoutResourceFor(workspaceId, windowManagerLayoutResourceFixture.id),
        ],
      });
    }
  ),
  droverApiMock.put(
    "/api/workspaces/{workspace_id}/window-manager/layout-profiles/{profile_id}",
    ({ params }) =>
      HttpResponse.json({
        record: layoutResourceFor(String(params.workspace_id), String(params.profile_id)),
      })
  ),
  droverApiMock.delete(
    "/api/workspaces/{workspace_id}/window-manager/layout-profiles/{profile_id}",
    () => new HttpResponse(null, { status: 204 })
  ),

  droverApiMock.get("/api/settings/observability", () =>
    HttpResponse.json(settingsObservabilitySectionFixture)
  ),
  droverApiMock.patch("/api/settings/observability", () =>
    HttpResponse.json(mutationResult("observability"))
  ),

  droverApiMock.get("/api/settings/hooks-extensions", () =>
    HttpResponse.json(settingsHooksExtensionsSectionFixture)
  ),
  droverApiMock.patch("/api/settings/hooks-extensions", () =>
    HttpResponse.json(mutationResult("hooks-extensions", true))
  ),

  droverApiMock.get("/api/settings/providers", () =>
    HttpResponse.json(settingsProvidersCollectionFixture)
  ),
  droverApiMock.get("/api/settings/providers/{name}", ({ params }) => {
    const name = String(params.name);
    const provider = settingsProviderFixtures.find(entry => entry.name === name);

    if (!provider) {
      return HttpResponse.json({ error: `Provider not found: ${name}` }, { status: 404 });
    }

    return HttpResponse.json({ provider });
  }),
  droverApiMock.put("/api/settings/providers/{name}", () =>
    HttpResponse.json(mutationResult("providers", true))
  ),
  droverApiMock.delete("/api/settings/providers/{name}", () =>
    HttpResponse.json(mutationResult("providers", true))
  ),

  droverApiMock.get("/api/settings/hooks", ({ request }) =>
    HttpResponse.json(settingsHooksTarget(request))
  ),
  droverApiMock.put("/api/settings/hooks/{name}", () =>
    HttpResponse.json(mutationResult("hooks-extensions", true))
  ),
  droverApiMock.delete("/api/settings/hooks/{name}", () =>
    HttpResponse.json(mutationResult("hooks-extensions", true))
  ),

  droverApiMock.get("/api/settings/mcp-servers", ({ request }) => {
    const url = new URL(request.url);
    const scope = url.searchParams.get("scope");
    const workspaceId = url.searchParams.get("workspace_id");

    if (scope === "workspace" && workspaceId) {
      return HttpResponse.json({
        ...settingsMCPServersCollectionFixture,
        mcp_servers: [],
        scope: "workspace",
        workspace_id: workspaceId,
      });
    }

    return HttpResponse.json(settingsMCPServersCollectionFixture);
  }),
  // Public management resolves a logical name and explicit owner; omitted owner is manual.
  droverApiMock.get("/api/settings/mcp-servers/{name}", ({ request, params }) => {
    const url = new URL(request.url);
    const name = String(params.name);
    const owner = url.searchParams.get("owner")?.trim();
    const known = [
      ...mcpExtensionServerFixtures,
      ...settingsMCPServerFixtures,
      ...mcpManagementServerFixtures,
    ];
    const server = known.find(
      entry => entry.name === name && (entry.owner ?? "manual") === (owner || "manual")
    );
    if (!server) {
      return HttpResponse.json({ error: `MCP server ${name} not found` }, { status: 404 });
    }
    return HttpResponse.json({ server });
  }),
  droverApiMock.put("/api/settings/mcp-servers/{name}", () =>
    HttpResponse.json(mutationResult("mcp-servers", true))
  ),
  droverApiMock.delete("/api/settings/mcp-servers/{name}", () =>
    HttpResponse.json(mutationResult("mcp-servers", true))
  ),
  // Runtime inventory: no coding-agent servers by default, so a story or test opts into groups.
  droverApiMock.get("/api/settings/runtime-mcp-servers", () =>
    HttpResponse.json(runtimeMCPInventoryFixture([]))
  ),
  droverApiMock.put("/api/settings/mcp-servers/{name}/approval", ({ params }) =>
    HttpResponse.json({
      approval: {
        server_name: String(params.name),
        workspace_id: "ws-platform",
        profile: "default",
        state: "allowed",
        approved_at: "2026-11-14T16:31:00Z",
      },
    })
  ),
  droverApiMock.post("/api/settings/mcp-servers/{name}/auth/begin", () =>
    HttpResponse.json(mcpAuthBeginFixture)
  ),
  droverApiMock.post("/api/settings/mcp-servers/{name}/auth/exchange", ({ request, params }) =>
    HttpResponse.json({
      ...mcpAuthStatusAuthenticatedFixture,
      ...mcpAuthTarget(request, String(params.name)),
    })
  ),
  droverApiMock.post("/api/settings/mcp-servers/{name}/auth/logout", ({ request, params }) =>
    HttpResponse.json({
      ...mcpAuthStatusAuthenticatedFixture,
      ...mcpAuthTarget(request, String(params.name)),
      status: "needs_login",
      token_present: false,
      diagnostic: "login required",
    })
  ),

  droverApiMock.get("/api/settings/apply", ({ request }) =>
    HttpResponse.json(applyRecordsForUrl(request))
  ),
  droverApiMock.post("/api/settings/reload", () =>
    HttpResponse.json(settingsReloadBlockedFixture)
  ),

  droverApiMock.post("/api/settings/actions/restart", () =>
    HttpResponse.json(settingsRestartResponseFixture, { status: 202 })
  ),
  droverApiMock.get("/api/settings/actions/restart/{operation_id}", () =>
    HttpResponse.json(settingsRestartStatusFixture)
  ),
];
