import { initClient, UnknownStatusError, type InitClientArgs } from "@ts-rest/core";
import { apiContract } from "./contract";

export type ApiClientOptions = Omit<InitClientArgs, "baseUrl">;

export function createApiClient(baseUrl: string, options: ApiClientOptions = {}) {
  return initClient(apiContract, {
    baseUrl,
    throwOnUnknownStatus: true,
    baseHeaders: {},
    ...options,
  });
}

type SuccessStatus = 200 | 201 | 202 | 203 | 204 | 205 | 206 | 207 | 208 | 226;

type SuccessBody<TResponse> = Extract<TResponse, { status: SuccessStatus }> extends { body: infer TBody }
  ? TBody
  : never;

type UnwrappedClient<TClient> = {
  [K in keyof TClient]: TClient[K] extends (...args: infer TArgs) => Promise<infer TResponse>
    ? (...args: TArgs) => Promise<SuccessBody<TResponse>>
    : TClient[K];
};

type RouteCall = (...args: unknown[]) => Promise<unknown>;
type RouteResponse = { status: number; body: unknown };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isRouteResponse(value: unknown): value is RouteResponse {
  return isRecord(value)
    && "status" in value
    && typeof value.status === "number"
    && "body" in value;
}

/** A refusal from the daemon: its HTTP status and, when it sent one, the
 *  `code` (`busy`, `solution_closed`, `scan_warning`, …) callers branch on. */
export class ApiResponseError extends Error {
  constructor(
    message: string,
    public status: number,
    public code: string | undefined,
  ) {
    super(message);
    this.name = "ApiResponseError";
  }
}

function refusal(body: unknown, status: number): ApiResponseError {
  return new ApiResponseError(errorMessageFromResponse(body, status), status, errorCode(body));
}

function errorCode(body: unknown): string | undefined {
  if (typeof body === "string") {
    try {
      return errorCode(JSON.parse(body) as unknown);
    } catch {
      return undefined;
    }
  }
  return isRecord(body) && typeof body.code === "string" ? body.code : undefined;
}

function unwrapResponse(response: unknown): unknown {
  if (!isRouteResponse(response)) {
    throw new Error("Malformed API client response");
  }
  if (response.status < 200 || response.status >= 300) {
    throw refusal(response.body, response.status);
  }
  return response.body;
}

function errorMessageFromResponse(body: unknown, status: number): string {
  if (typeof body === "string") {
    try {
      const parsed = JSON.parse(body) as unknown;
      return errorMessageFromResponse(parsed, status);
    } catch {
      return body.trim() || `HTTP ${status}`;
    }
  }
  if (body && typeof body === "object" && "error" in body && typeof body.error === "string") {
    return body.error;
  }
  return `HTTP ${status}`;
}

// ts-rest interpolates path params verbatim, so names like `feature/foo`
// must be encoded before they are inserted into `/api/.../:name/...`.
function withEncodedPathParams(args: unknown[]): unknown[] {
  const [first, ...rest] = args;
  if (!first || typeof first !== "object" || !("params" in first) || !first.params || typeof first.params !== "object") {
    return args;
  }

  const encodedParams = Object.fromEntries(
    Object.entries(first.params).map(([key, value]) => [key, encodeURIComponent(String(value))]),
  );

  return [
    {
      ...first,
      params: encodedParams,
    },
    ...rest,
  ];
}

function wrapRouteCall(routeCall: RouteCall): RouteCall {
  return async (...args: unknown[]) => {
    let response: unknown;
    try {
      response = await routeCall(...withEncodedPathParams(args));
    } catch (err) {
      // A status the contract does not declare still carries the daemon's
      // message and code.
      if (err instanceof UnknownStatusError && isRouteResponse(err.response)) {
        throw refusal(err.response.body, err.response.status);
      }
      throw err;
    }
    return unwrapResponse(response);
  };
}

function wrapClient<TClient extends Record<string, unknown>>(client: TClient): UnwrappedClient<TClient> {
  return Object.fromEntries(
    Object.entries(client).map(([key, value]) => {
      if (typeof value === "function") {
        return [key, wrapRouteCall((...args) => Promise.resolve(Reflect.apply(value, undefined, args)))];
      }
      if (isRecord(value)) {
        return [key, wrapClient(value)];
      }
      return [key, value];
    }),
  ) as UnwrappedClient<TClient>;
}

export function createApi(baseUrl: string, options: ApiClientOptions = {}): UnwrappedClient<ReturnType<typeof createApiClient>> {
  return wrapClient(createApiClient(baseUrl, options));
}
