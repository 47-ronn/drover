import {
  createOpenApiHttp,
  type PathsFor,
  type RequestBodyFor,
  type ResponseBodyFor,
  type ResponseResolverInfo,
} from "openapi-msw";

import type { paths as droverPaths } from "@drover/client";

export const droverApiMock = createOpenApiHttp<droverPaths>({ baseUrl: "*" });

export type DroverApiMockMethod = "delete" | "get" | "patch" | "post" | "put";

interface DroverApiMockHandlersByMethod {
  delete: typeof droverApiMock.delete;
  get: typeof droverApiMock.get;
  patch: typeof droverApiMock.patch;
  post: typeof droverApiMock.post;
  put: typeof droverApiMock.put;
}

export type DroverApiPathForMethod<Method extends DroverApiMockMethod> = PathsFor<
  DroverApiMockHandlersByMethod[Method]
>;

export type DroverApiRequestBodyForMethod<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = RequestBodyFor<DroverApiMockHandlersByMethod[Method], Path>;

export type DroverApiResponseBodyForMethod<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = ResponseBodyFor<DroverApiMockHandlersByMethod[Method], Path>;

export type DroverApiResponseHelperFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = ResponseResolverInfo<droverPaths, Path, Method>["response"];

type DroverApiOperationFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = Path extends keyof droverPaths
  ? Method extends keyof droverPaths[Path]
    ? NonNullable<droverPaths[Path][Method]>
    : never
  : never;

export type DroverApiResponsesFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = DroverApiOperationFor<Method, Path> extends { responses: infer Responses } ? Responses : never;

export type DroverApiPathForMethodStatus<
  Method extends DroverApiMockMethod,
  Status extends PropertyKey,
> = {
  [Path in DroverApiPathForMethod<Method>]: Status extends keyof DroverApiResponsesFor<
    Method,
    Path
  >
    ? Path
    : never;
}[DroverApiPathForMethod<Method>];

type DroverApiContentFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
  Status extends keyof DroverApiResponsesFor<Method, Path>,
> = DroverApiResponsesFor<Method, Path>[Status] extends { content: infer Content }
  ? Content
  : never;

type JsonMediaType = `${string}/${string}json`;

export type DroverApiJsonResponseFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
  Status extends keyof DroverApiResponsesFor<Method, Path>,
> = DroverApiContentFor<Method, Path, Status>[keyof DroverApiContentFor<Method, Path, Status> &
  JsonMediaType];

export type DroverApiOkJsonResponseFor<
  Method extends DroverApiMockMethod,
  Path extends DroverApiPathForMethod<Method>,
> = DroverApiJsonResponseFor<Method, Path, 200 & keyof DroverApiResponsesFor<Method, Path>>;
