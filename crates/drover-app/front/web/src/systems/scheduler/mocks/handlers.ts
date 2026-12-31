import { HttpResponse, type HttpHandler } from "msw";
import { droverApiMock } from "@/storybook/openapi-msw";

import {
  schedulerBacklogFixture,
  schedulerDrainResultFixture,
  schedulerPausedStatusFixture,
  schedulerStatusFixture,
} from "./fixtures";

export const handlers: HttpHandler[] = [
  droverApiMock.get("/api/scheduler", () =>
    HttpResponse.json({ scheduler: schedulerStatusFixture })
  ),
  droverApiMock.post("/api/scheduler/pause", async ({ request }) => {
    const body = (await request.json().catch(() => ({}))) as { reason?: string };
    return HttpResponse.json({
      scheduler: {
        ...schedulerPausedStatusFixture,
        paused_reason: body.reason ?? schedulerPausedStatusFixture.paused_reason,
      },
    });
  }),
  droverApiMock.post("/api/scheduler/resume", () =>
    HttpResponse.json({ scheduler: { ...schedulerStatusFixture, paused: false } })
  ),
  droverApiMock.post("/api/scheduler/drain", () => HttpResponse.json(schedulerDrainResultFixture)),
  droverApiMock.get("/api/scheduler/backlog", () =>
    HttpResponse.json({ backlog: schedulerBacklogFixture })
  ),
];
