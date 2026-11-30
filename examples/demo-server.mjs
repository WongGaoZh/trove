import http from "node:http";

const PORT = Number(process.env.DEMO_PORT ?? 8787);

const server = http.createServer((request, response) => {
  let body = "";
  request.setEncoding("utf8");
  request.on("data", (chunk) => {
    body += chunk;
  });
  request.on("end", () => {
    const url = new URL(request.url ?? "/", `http://127.0.0.1:${PORT}`);
    let status = 200;
    let payload;

    if (url.pathname === "/login") {
      payload = { token: "demo-token", echo: body };
    } else if (url.pathname === "/dealers") {
      const authorization = request.headers.authorization ?? "";
      status = authorization === "Bearer demo-token" ? 200 : 401;
      payload = {
        status: status === 200 ? "ok" : "unauthorized",
        authorization,
        dealers: status === 200 ? [{ id: 1, name: "Demo Dealer" }] : [],
      };
    } else {
      payload = {
        method: request.method,
        path: url.pathname,
        query: url.search,
        headers: request.headers,
        body,
      };
    }

    const encoded = JSON.stringify(payload);
    response.writeHead(status, {
      "content-type": "application/json",
      "content-length": Buffer.byteLength(encoded),
    });
    response.end(encoded);
  });
});

server.listen(PORT, "127.0.0.1", () => {
  console.log(`Demo server listening on http://127.0.0.1:${PORT}`);
});
