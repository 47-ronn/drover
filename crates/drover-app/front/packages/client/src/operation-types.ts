import type { operations as droverOperations } from "./generated/openapi/drover-openapi.js";

type OperationResponses<Operation> = Operation extends { responses: infer Responses }
  ? Responses
  : never;

type OperationRequestBodyContent<RequestBody> = RequestBody extends {
  content: { "application/json": infer Body };
}
  ? Body
  : never;

type OperationRequest<Operation> = Operation extends { requestBody: infer RequestBody }
  ? OperationRequestBodyContent<RequestBody>
  : Operation extends { requestBody?: infer RequestBody }
    ? OperationRequestBodyContent<RequestBody>
    : never;

type OperationQueryParams<Operation> = Operation extends {
  parameters?: { query?: infer Query };
}
  ? Query
  : never;

type OperationPathParams<Operation> = Operation extends {
  parameters?: { path?: infer Path };
}
  ? Path
  : never;

type ContentBody<T> = T extends { content: { "application/json": infer Body } }
  ? Body
  : T extends { content: { "text/plain": infer Body } }
    ? Body
    : T extends { content: { "text/event-stream": infer Body } }
      ? Body
      : never;

type OperationResponseFor<
  Operations,
  Id extends keyof Operations,
  Status extends keyof OperationResponses<Operations[Id]>,
> = ContentBody<OperationResponses<Operations[Id]>[Status]>;

type OperationRequestBodyFor<Operations, Id extends keyof Operations> = OperationRequest<
  Operations[Id]
>;

type OperationQueryFor<Operations, Id extends keyof Operations> = OperationQueryParams<
  Operations[Id]
>;

type OperationPathFor<Operations, Id extends keyof Operations> = OperationPathParams<
  Operations[Id]
>;

export type OperationId = keyof droverOperations;

export type OperationResponse<
  Id extends OperationId,
  Status extends keyof OperationResponses<droverOperations[Id]>,
> = OperationResponseFor<droverOperations, Id, Status>;

export type OperationRequestBody<Id extends OperationId> = OperationRequestBodyFor<
  droverOperations,
  Id
>;

export type OperationQuery<Id extends OperationId> = OperationQueryFor<droverOperations, Id>;

export type OperationPath<Id extends OperationId> = OperationPathFor<droverOperations, Id>;
