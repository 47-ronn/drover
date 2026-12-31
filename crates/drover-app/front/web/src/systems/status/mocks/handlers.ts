import { HttpResponse, type HttpHandler } from "msw";
import { droverApiMock } from "@/storybook/openapi-msw";

import { runtimeIdentityFixture, statusFixture } from "./fixtures";

export const handlers: HttpHandler[] = [
  droverApiMock.get("/api/status/identity", () => HttpResponse.json(runtimeIdentityFixture)),
  droverApiMock.get("/api/status", () => HttpResponse.json(statusFixture)),
  droverApiMock.get("/api/doctor", () =>
    HttpResponse.json({
      schema_version: "2026-05-20",
      generated_at: statusFixture.generated_at,
      duration_ms: 12,
      status: "ok",
      summary: {
        total: 0,
        counts_by_severity: {},
      },
      items: [],
    })
  ),
];
