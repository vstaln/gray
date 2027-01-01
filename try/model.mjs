import http from "node:http";
const turns = (said) => {
  const last = said.at(-1);
  const text = typeof last.content === "string" ? last.content : (last.content ?? []).map((c) => c.text ?? "").join("");
  const tools = said.filter((m) => m.role === "tool").length;
  const run = (command) => ({command});
  if (last.role !== "tool") return run("kit browser_open --url http://shop.test/signin");
  if (/Hello Ana/.test(text)) return "You're signed in, and order 12 is on its way.";
  if (/for the person only/.test(text) && tools === 1) return run("kit browser_hand_over --why 'Sign in so I can look up your order.'");
  return text.split("\n")[0].slice(0, 300);
};
http.createServer((ask, answer) => {
  let body = "";
  ask.on("data", (d) => (body += d)).on("end", () => {
    if (!ask.url.includes("/chat/completions")) return answer.writeHead(404).end();
    const {messages, tools} = JSON.parse(body);
    const next = tools ? turns(messages) : "Order at the lamp shop";
    answer.writeHead(200, {"content-type": "text/event-stream"});
    const row = (delta, finish_reason = null) => answer.write(`data: ${JSON.stringify({id: "c", object: "chat.completion.chunk", model: "mock", choices: [{index: 0, delta, finish_reason}]})}\n\n`);
    if (typeof next === "string") { row({content: next}); row({}, "stop"); }
    else row({tool_calls: [{index: 0, id: `t${messages.length}`, type: "function", function: {name: "bash", arguments: JSON.stringify(next)}}]}, "tool_calls");
    answer.end("data: [DONE]\n\n");
  });
}).listen(8123, "127.0.0.1");
