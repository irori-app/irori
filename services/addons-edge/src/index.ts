import { createApp } from "./router.ts";
import type { Env, ExecutionContextLike } from "./types.ts";

const app = createApp();

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContextLike): Promise<Response> {
    return app.fetch(request, env, ctx);
  },
};
