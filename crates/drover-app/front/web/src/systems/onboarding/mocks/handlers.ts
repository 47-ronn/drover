import { HttpResponse, type HttpHandler } from "msw";
import { droverApiMock } from "@/storybook/openapi-msw";

import { onboardingCompletedFixture, onboardingIncompleteFixture } from "./fixtures";

export const handlers: HttpHandler[] = [
  droverApiMock.get("/api/onboarding", () =>
    HttpResponse.json({ onboarding: onboardingCompletedFixture })
  ),
  droverApiMock.post("/api/onboarding/complete", () =>
    HttpResponse.json({ onboarding: onboardingCompletedFixture })
  ),
  droverApiMock.delete("/api/onboarding", () =>
    HttpResponse.json({ onboarding: onboardingIncompleteFixture })
  ),
];
