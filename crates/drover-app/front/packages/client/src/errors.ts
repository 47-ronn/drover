/** The daemon returned an HTTP error. Secrets and request headers are never retained. */
export class DroverApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly details: unknown;
  readonly currentTurnId: string | undefined;

  constructor(status: number, body: unknown, statusText = "") {
    const payload = body !== null && typeof body === "object" ? body : {};
    const field = (key: string): string | undefined => {
      const value: unknown = Reflect.get(payload, key);
      return typeof value === "string" && value.length > 0 ? value : undefined;
    };
    super(field("error") ?? field("message") ?? (statusText || `HTTP ${status}`));
    this.name = "DroverApiError";
    this.status = status;
    this.code = field("code") ?? `http_${status}`;
    this.details = Reflect.get(payload, "details");
    this.currentTurnId = field("current_turn_id");
  }
}

export class DroverUnavailableError extends Error {
  override name = "DroverUnavailableError";
}

export class DroverConfigError extends Error {
  override name = "DroverConfigError";
}

export class DroverStreamError extends Error {
  override name = "DroverStreamError";
}

export class DroverBinaryNotFoundError extends Error {
  override name = "DroverBinaryNotFoundError";
}

export async function responseError(response: Response): Promise<DroverApiError> {
  let body: unknown;
  try {
    body = await response.json();
  } catch {
    // A proxy's non-JSON error still has a useful HTTP status.
  }
  return new DroverApiError(response.status, body, response.statusText);
}
