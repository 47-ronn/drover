// node resolves ESM specifiers literally; their bundler-resolved sources
// (web/src/systems/os/lib/*.ts and friends) import siblings extensionless —
// Vite's resolution. This hook completes those specifiers so the suite can
// parse the bridge's answers through THEIR OWN zod contracts (the strictest
// guard there is). Ride it with tests/ts-ext-register.mjs via node --import.
export async function resolve(specifier, context, next) {
  try {
    return await next(specifier, context);
  } catch (error) {
    if (
      error instanceof Error &&
      "code" in error &&
      /** @type {{code?: string}} */ (error).code === "ERR_MODULE_NOT_FOUND" &&
      (specifier.startsWith("./") || specifier.startsWith("../"))
    ) {
      return next(`${specifier}.ts`, context);
    }
    throw error;
  }
}
