import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer as createProxy } from "node:http";
import { createServer as createSecure, type Server } from "node:https";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "./inside";
import { nav, open, shows } from "./steps";
import { expect } from "./world";

// A stand-in for Claude and ChatGPT.
const port = 28443;
const asked: string[] = [];
let server: Server;
// Everything that is not for this computer goes through a proxy that knows no other place, so that nothing leaves it.
const proxy = createProxy().on("connect", (q, socket) => {
  socket.on("error", () => {});
  if (!["api.anthropic.com:443", "api.openai.com:443"].includes(q.url!)) return void socket.end("HTTP/1.1 403 Forbidden\r\n\r\n");
  const to = connect(port, "127.0.0.1", () => (socket.write("HTTP/1.1 200 OK\r\n\r\n"), to.pipe(socket), socket.pipe(to)));
  to.on("error", () => socket.destroy());
});
test.use({ launchOptions: { executablePath: process.env.CHROMIUM, args: ["--proxy-server=127.0.0.1:28444", "--proxy-bypass-list=127.0.0.1", "--ignore-certificate-errors"] } });
test.beforeAll(() => {
  const d = mkdtempSync(join(tmpdir(), "cert-"));
  execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", join(d, "k"), "-out", join(d, "c"), "-days", "2", "-subj", "/CN=api.anthropic.com"], { stdio: "ignore" });
  server = createSecure({ key: readFileSync(join(d, "k")), cert: readFileSync(join(d, "c")) }, (q, r) => {
    const cors = { "access-control-allow-origin": "*", "access-control-allow-headers": "*", "access-control-allow-methods": "*" };
    if (q.method === "OPTIONS") return void r.writeHead(204, cors).end();
    let body = "";
    q.on("data", (c) => (body += c));
    q.on("end", () => {
      asked.push(body);
      const wantsCommand = /json_schema/.test(body);
      const text = wantsCommand ? JSON.stringify({ command: "du -sh /var/log", explanation: "Shows how large the logs are.", destructive: false }) : "**All good.** Run `uptime` next.";
      if (q.url === "/v1/responses") return void r.writeHead(200, { ...cors, "content-type": "application/json" }).end(JSON.stringify({ status: "completed", output: [{ type: "message", content: [{ type: "output_text", text }] }] }));
      r.writeHead(200, { ...cors, "content-type": "application/json" }).end(JSON.stringify({ id: "msg_1", type: "message", role: "assistant", model: "claude", content: [{ type: "text", text }], stop_reason: "end_turn", stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } }));
    });
  }).listen(port, "127.0.0.1");
  proxy.listen(28444, "127.0.0.1");
  rmSync(d, { recursive: true });
});
test.afterAll(() => void (server.close(), proxy.close()));

test("the assistant writes a command and explains output", async ({ app, sshd }) => {
  await nav(app, "Settings");
  await app.getByLabel("Anthropic or OpenAI API key").fill("nonsense");
  await app.getByText(/start with “sk-ant-”/).waitFor();
  await app.getByLabel("Anthropic or OpenAI API key").fill("sk-ant-not-a-real-key");
  await app.getByRole("button", { name: "Use Claude" }).click();
  await app.getByText("Claude is ready. Open it").waitFor();
  await open(app, sshd);
  await app.keyboard.type("echo only-on-screen\n");
  await shows(app, /^only-on-screen$/m);
  await app.getByRole("button", { name: "More" }).last().click();
  await app.getByRole("menuitem", { name: "Describe a command" }).click();
  await app.getByLabel("What to do").fill("how big are the logs");
  await app.keyboard.press("Enter");
  await app.getByText("Shows how large the logs are.").waitFor();
  expect(asked.at(-1)).toContain("how big are the logs");
  expect(asked.at(-1)).not.toContain("only-on-screen");
  await app.getByRole("button", { name: "Insert" }).click();
  await shows(app, /du -sh \/var\/log$/);
  await app.getByRole("button", { name: "More" }).last().click();
  await app.getByRole("menuitem", { name: "Explain this output" }).click();
  await app.getByLabel("Question").press("Enter");
  await app.getByText("All good.").waitFor();
  expect(asked.at(-1)).toContain("only-on-screen");
  expect(asked.at(-1)).toContain("claude");

  // The same with a key of OpenAI.
  await app.evaluate(() => window.testing.core.data("set_local", { name: "claude-api-key", text: "sk-not-a-real-key" }));
  await app.getByLabel("Question").press("Enter");
  await expect.poll(() => asked.at(-1)).toContain("gpt");
  await app.getByText("All good.").waitFor();
});
