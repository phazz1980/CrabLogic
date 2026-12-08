export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health") {
      return new Response("ok", { status: 200 });
    }
    if (!url.pathname.startsWith("/bot") && !url.pathname.startsWith("/file/bot")) {
      return new Response("Not Found", { status: 404 });
    }
    // Fail closed: without BOT_ID the proxy would relay any bot token.
    const ok =
      env.BOT_ID &&
      (url.pathname.startsWith(`/bot${env.BOT_ID}:`) ||
        url.pathname.startsWith(`/file/bot${env.BOT_ID}:`));
    if (!ok) {
      return new Response("Forbidden", { status: 403 });
    }

    const headers = new Headers();
    for (const [k, v] of request.headers.entries()) {
      const lower = k.toLowerCase();
      if (lower === "host" || lower.startsWith("cf-") || lower === "x-forwarded-for" ||
        lower === "authorization" || lower === "cookie") {
        continue;
      }
      headers.set(k, v);
    }

    const upstream = `https://api.telegram.org${url.pathname}${url.search}`;
    const init = { method: request.method, headers, redirect: "manual" };
    if (request.method !== "GET" && request.method !== "HEAD") {
      init.body = request.body;
    }
    return fetch(upstream, init);
  },
};
