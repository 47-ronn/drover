// The suite's resolver side: run the bridge tests as
//   node --import ./tests/ts-ext-register.mjs --test tests/drover-bridge.test.mjs
// so THEIR OWN zod schemas (extensionless sibling imports) load and the
// executor's answers parse under their real contracts.
import { register } from "node:module";

register("./ts-ext-loader.mjs", import.meta.url);
