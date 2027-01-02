const STORAGE_KEY = "gray.customFrontend.conn";
const BACKOFF_MS = [1000, 2000, 4000, 8000, 15000];

function randomId(prefix) {
  if (globalThis.crypto && typeof globalThis.crypto.randomUUID === "function") {
    return `${prefix}-${globalThis.crypto.randomUUID()}`;
  }
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

function defaultHttpUrl() {
  if (typeof globalThis.location === "undefined") {
    return "http://127.0.0.1:4729";
  }
  return globalThis.location.origin;
}

function httpToWs(httpUrl) {
  const u = new URL(httpUrl);
  u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
  u.pathname = "/ws";
  u.search = "";
  u.hash = "";
  return u.toString();
}

function wsToHttp(wsUrl) {
  const u = new URL(wsUrl);
  u.protocol = u.protocol === "wss:" ? "https:" : "http:";
  u.pathname = "";
  u.search = "";
  u.hash = "";
  return u.toString().replace(/\/$/, "");
}

function readHashParams(hash) {
  const raw = hash.startsWith("#") ? hash.slice(1) : hash;
  if (!raw || raw.startsWith("/")) {
    return new URLSearchParams();
  }
  return new URLSearchParams(raw);
}

export function readConnection(overrides = {}) {
  const injected =
    typeof globalThis !== "undefined" && globalThis.__GRAY__ && typeof globalThis.__GRAY__ === "object"
      ? globalThis.__GRAY__
      : {};

  let stored = {};
  try {
    if (typeof globalThis.sessionStorage !== "undefined") {
      const raw = globalThis.sessionStorage.getItem(STORAGE_KEY);
      if (raw) stored = JSON.parse(raw);
    }
  } catch {}

  let queryWs = null;
  let queryHttp = null;
  let queryToken = null;
  let hadUrlParams = false;

  if (typeof globalThis.location !== "undefined") {
    const search = new URLSearchParams(globalThis.location.search || "");
    const hash = readHashParams(globalThis.location.hash || "");
    queryWs = search.get("gray_ws") || hash.get("gray_ws");
    queryHttp = search.get("gray_http") || hash.get("gray_http");
    queryToken =
      search.get("gray_token") ||
      search.get("token") ||
      hash.get("gray_token") ||
      hash.get("token");

    if (
      search.has("gray_token") ||
      search.has("token") ||
      search.has("gray_ws") ||
      search.has("gray_http")
    ) {
      hadUrlParams = true;
      search.delete("gray_token");
      search.delete("token");
      search.delete("gray_ws");
      search.delete("gray_http");
    }
    let nextHash = globalThis.location.hash || "";
    if (hash.has("gray_token") || hash.has("token") || hash.has("gray_ws") || hash.has("gray_http")) {
      hadUrlParams = true;
      hash.delete("gray_token");
      hash.delete("token");
      hash.delete("gray_ws");
      hash.delete("gray_http");
      const rest = hash.toString();
      nextHash = rest ? `#${rest}` : "";
    }
    if (hadUrlParams && typeof globalThis.history !== "undefined" && globalThis.history.replaceState) {
      const q = search.toString();
      const nextUrl = `${globalThis.location.pathname}${q ? `?${q}` : ""}${nextHash}`;
      try {
        globalThis.history.replaceState(null, "", nextUrl);
      } catch {}
    }
  }

  let wsUrl = overrides.wsUrl || queryWs || injected.wsUrl || stored.wsUrl || null;
  let httpUrl = overrides.httpUrl || queryHttp || injected.httpUrl || stored.httpUrl || null;
  const token = overrides.token || queryToken || injected.token || stored.token || "";

  if (!httpUrl && wsUrl) {
    httpUrl = wsToHttp(wsUrl);
  }
  if (!httpUrl) {
    httpUrl = defaultHttpUrl();
  }
  if (!wsUrl) {
    wsUrl = httpToWs(httpUrl);
  }

  const conn = { wsUrl, httpUrl: httpUrl.replace(/\/$/, ""), token };
  if (token) {
    try {
      if (typeof globalThis.sessionStorage !== "undefined") {
        globalThis.sessionStorage.setItem(STORAGE_KEY, JSON.stringify(conn));
      }
    } catch {}
  }
  return conn;
}

function withToken(wsUrl, token) {
  const u = new URL(wsUrl);
  if (token) {
    u.searchParams.set("token", token);
  }
  return u.toString();
}

export class GrayChat {
  constructor(conn, opts = {}) {
    this.conn = conn;
    this.cwd = opts.cwd || "";
    this.sessionId = opts.session || null;
    this.chatId = opts.chat || null;
    this.lastN = typeof opts.after === "number" ? opts.after : null;
    this.clientId = opts.client || randomId("web");
    this.env = opts.env || null;
    this.ws = null;
    this.closed = false;
    this.attached = false;
    this.running = false;
    this.hello = null;
    this.asks = new Map();
    this.k = 0;
    this.reqSeq = 0;
    this.owed = [];
    this.pending = new Map();
    this.listeners = new Map();
    this.failures = 0;
    this.reconnectTimer = null;
    this._readyResolve = null;
    this._readyReject = null;
    this.ready = new Promise((resolve, reject) => {
      this._readyResolve = resolve;
      this._readyReject = reject;
    });
    this._connect();
  }

  on(event, fn) {
    let set = this.listeners.get(event);
    if (!set) {
      set = new Set();
      this.listeners.set(event, set);
    }
    set.add(fn);
    return () => set.delete(fn);
  }

  _emit(event, payload) {
    const specific = this.listeners.get(event);
    if (specific) {
      for (const fn of [...specific]) {
        try {
          fn(payload);
        } catch {}
      }
    }
    if (event !== "*") {
      const any = this.listeners.get("*");
      if (any) {
        for (const fn of [...any]) {
          try {
            fn({ event, payload });
          } catch {}
        }
      }
    }
  }

  _connect() {
    if (this.closed) return;
    const ws = new WebSocket(withToken(this.conn.wsUrl, this.conn.token));
    this.ws = ws;
    let greeted = false;

    ws.addEventListener("message", (ev) => {
      let msg;
      try {
        msg = JSON.parse(typeof ev.data === "string" ? ev.data : "");
      } catch {
        return;
      }
      if (!greeted) {
        greeted = true;
        if (!this.cwd && msg.home) {
          this.cwd = msg.home;
        }
        const attachReq = {
          op: "attach",
          client: this.clientId,
          chat: this.chatId,
          session: this.sessionId,
          cwd: this.cwd,
          after: this.lastN,
        };
        if (this.env) {
          attachReq.env = this.env;
        }
        ws.send(JSON.stringify(attachReq));
        return;
      }
      if (!this.attached) {
        if (msg.type === "attached") {
          this.attached = true;
          this.failures = 0;
          this.chatId = msg.chat || this.chatId;
          const seen = typeof msg.seen === "number" ? msg.seen : 0;
          this.owed = this.owed.filter((item) => item.k > seen);
          for (const item of this.owed) {
            ws.send(JSON.stringify({ k: item.k, row: item.row }));
          }
          this._emit("attached", msg);
          this._emit("open", msg);
          if (this._readyResolve) {
            const resolve = this._readyResolve;
            this._readyResolve = null;
            this._readyReject = null;
            resolve(this);
          }
        } else {
          const err = new Error(msg.error || "Failed to attach to chat");
          this._emit("error", err);
          if (this._readyReject) {
            const reject = this._readyReject;
            this._readyResolve = null;
            this._readyReject = null;
            reject(err);
          }
          this.close();
        }
        return;
      }
      if (typeof msg.ack === "number") {
        this.owed = this.owed.filter((item) => item.k > msg.ack);
        return;
      }
      if (msg.ended === true) {
        this.close();
        return;
      }
      if (typeof msg.n !== "number" || !msg.row || typeof msg.row !== "object") {
        return;
      }
      const row = msg.row;
      if (row.type !== "snapshot" && this.lastN !== null && msg.n <= this.lastN) {
        return;
      }
      this.lastN = msg.n;
      this._handleRow(row, msg.n);
    });

    ws.addEventListener("close", () => {
      this.attached = false;
      this.ws = null;
      if (this.closed) {
        this._rejectPending(new Error("Chat closed"));
        this._emit("close", {});
        return;
      }
      const delay = BACKOFF_MS[Math.min(this.failures, BACKOFF_MS.length - 1)];
      this.failures += 1;
      this._emit("reconnecting", { attempt: this.failures, delayMs: delay });
      this.reconnectTimer = setTimeout(() => this._connect(), delay);
    });

    ws.addEventListener("error", () => {});
  }

  _handleRow(row, n) {
    if (typeof row.session_id === "string" && row.session_id) {
      this.sessionId = row.session_id;
    }
    if (row.type === "hello") {
      this.hello = row;
    } else if (row.type === "snapshot") {
      if (row.hello && typeof row.hello === "object") {
        this.hello = row.hello;
      }
      this.running = Boolean(row.running);
      this.asks.clear();
      if (Array.isArray(row.asks)) {
        for (const ask of row.asks) {
          if (typeof ask.ask_id === "number") {
            this.asks.set(ask.ask_id, ask.questions);
          }
        }
      }
    } else if (row.type === "turn_start") {
      this.running = true;
    } else if (row.type === "turn_end") {
      this.running = false;
      this.asks.clear();
    } else if (row.type === "ask" && typeof row.ask_id === "number") {
      this.asks.set(row.ask_id, row.questions);
    } else if (row.type === "answered" && typeof row.ask_id === "number") {
      this.asks.delete(row.ask_id);
    } else if (row.type === "stopped") {
      this.running = false;
      this.asks.clear();
    } else if (row.type === "result") {
      const id = row.id ?? row.req;
      const waiter = this.pending.get(id);
      if (waiter) {
        if (row.queued === true) {
          this._emit("queued", row);
        } else {
          this.pending.delete(id);
          if (row.ok === false) {
            waiter.reject(new Error(row.error || "Request failed"));
          } else {
            waiter.resolve(row);
          }
        }
      }
    }

    this._emit("row", { n, row });
    if (typeof row.type === "string") {
      this._emit(row.type, row);
    }
  }

  _rejectPending(err) {
    for (const waiter of this.pending.values()) {
      waiter.reject(err);
    }
    this.pending.clear();
  }

  send(row) {
    if (this.closed) {
      return Promise.reject(new Error("Chat is closed"));
    }
    this.reqSeq += 1;
    const id = row.id !== undefined ? row.id : this.reqSeq;
    const payload = { ...row, id };
    this.k += 1;
    const k = this.k;
    this.owed.push({ k, row: payload });
    if (this.ws && this.ws.readyState === WebSocket.OPEN && this.attached) {
      this.ws.send(JSON.stringify({ k, row: payload }));
    }
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
    });
  }

  prompt(text, attachments) {
    const row = { type: "prompt", text };
    if (attachments && attachments.length > 0) row.attachments = attachments;
    return this.send(row);
  }

  steer(text, attachments) {
    const row = { type: "steer", text };
    if (attachments && attachments.length > 0) row.attachments = attachments;
    return this.send(row);
  }

  command(line, pick) {
    const row = { type: "command", line };
    if (pick !== undefined) row.pick = pick;
    return this.send(row);
  }

  interrupt(steer) {
    const row = { type: "interrupt" };
    if (steer !== undefined) row.steer = steer;
    return this.send(row);
  }

  approve(askId, answers) {
    return this.send({ type: "approve", ask_id: askId, answers });
  }

  status() {
    return this.send({ type: "status" });
  }

  listCommands() {
    return this.send({ type: "list_commands" });
  }

  listModels(opts = {}) {
    return this.send({ type: "list_models", ...opts });
  }

  setModel(opts) {
    return this.send({ type: "set_model", ...opts });
  }

  jobs() {
    return this.send({ type: "jobs" });
  }

  stopJob(job) {
    return this.send({ type: "stop_job", job });
  }

  rewind(opts) {
    return this.send({ type: "rewind", ...opts });
  }

  again() {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ again: true }));
    }
  }

  renew() {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ renew: true }));
    }
  }

  end() {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ end: true }));
    }
    this.close();
  }

  close() {
    this.closed = true;
    if (this.reconnectTimer !== null) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.ws) {
      try {
        this.ws.close();
      } catch {}
      this.ws = null;
    }
    this._rejectPending(new Error("Chat closed"));
  }
}

export class GrayClient {
  constructor(conn, ws, greeting) {
    this.conn = conn;
    this.ws = ws;
    this.greeting = greeting;
    this.queue = [];
    this.closed = false;
    this.chats = new Set();
    this._bindSocket(ws);
  }

  _bindSocket(ws) {
    ws.addEventListener("message", (ev) => {
      let msg;
      try {
        msg = JSON.parse(typeof ev.data === "string" ? ev.data : "");
      } catch {
        return;
      }
      const next = this.queue.shift();
      if (!next) return;
      if (msg.ok === false) {
        next.reject(new Error(msg.error || "Gray request failed"));
      } else {
        next.resolve(msg);
      }
    });

    ws.addEventListener("close", () => {
      if (this.ws === ws) {
        this.ws = null;
      }
      while (this.queue.length > 0) {
        const item = this.queue.shift();
        item.reject(new Error("Connection to Gray closed"));
      }
    });
  }

  async _ensureOpen() {
    if (this.closed) {
      throw new Error("GrayClient is closed");
    }
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      return this.ws;
    }
    const { ws, greeting } = await openServeSocket(this.conn);
    this.greeting = greeting;
    this.ws = ws;
    this._bindSocket(ws);
    return ws;
  }

  async call(op, params = {}) {
    const ws = await this._ensureOpen();
    return new Promise((resolve, reject) => {
      this.queue.push({ resolve, reject });
      try {
        ws.send(JSON.stringify({ op, ...params }));
      } catch (err) {
        this.queue.pop();
        reject(err);
      }
    });
  }

  async rpc(op, params = {}) {
    const res = await fetch(`${this.conn.httpUrl}/gray/rpc`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: `Bearer ${this.conn.token}`,
      },
      body: JSON.stringify({ op, ...params }),
    });
    const data = await res.json();
    if (!res.ok || data.ok === false) {
      throw new Error(data.error || `HTTP ${res.status}`);
    }
    return data;
  }

  fileUrl(cwd, path) {
    const u = new URL(`${this.conn.httpUrl}/gray/file`);
    u.searchParams.set("cwd", cwd);
    u.searchParams.set("path", path);
    if (this.conn.token) {
      u.searchParams.set("token", this.conn.token);
    }
    return u.toString();
  }

  sessions(limit = 200) {
    return this.call("sessions", { limit });
  }

  held() {
    return this.call("held");
  }

  folders(path = "") {
    return this.call("folders", { path });
  }

  files(cwd, open = []) {
    return this.call("files", { cwd, open });
  }

  names(cwd) {
    return this.call("names", { cwd });
  }

  read(cwd, path) {
    return this.call("read", { cwd, path });
  }

  tree(cwd) {
    return this.call("tree", { cwd });
  }

  diff(cwd, from) {
    return this.call("diff", from ? { cwd, from } : { cwd });
  }

  subagents(opts = {}) {
    return this.call("subagents", opts);
  }

  subagent(opts) {
    return this.call("subagent", opts);
  }

  rename(session, title) {
    return this.call("rename", { session, title });
  }

  export(session) {
    return this.call("export", { session });
  }

  fork(session) {
    return this.call("fork", { session });
  }

  put(opts) {
    return this.call("put", opts);
  }

  query(cwd, requests = [], plugins = false) {
    return this.call("query", { cwd, requests, plugins });
  }

  attach(opts = {}) {
    const chat = new GrayChat(this.conn, {
      cwd: opts.cwd || this.greeting?.home || "",
      ...opts,
    });
    this.chats.add(chat);
    chat.on("close", () => this.chats.delete(chat));
    return chat;
  }

  watchSessions(intervalMs, onUpdate) {
    let active = true;
    let timer = null;
    const poll = async () => {
      if (!active) return;
      try {
        const data = await this.sessions();
        if (active) onUpdate(data);
      } catch {}
      if (active) {
        timer = setTimeout(poll, intervalMs);
      }
    };
    poll();
    return () => {
      active = false;
      if (timer !== null) clearTimeout(timer);
    };
  }

  close() {
    this.closed = true;
    for (const chat of [...this.chats]) {
      chat.close();
    }
    this.chats.clear();
    if (this.ws) {
      try {
        this.ws.close();
      } catch {}
      this.ws = null;
    }
  }
}

function openServeSocket(conn) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(withToken(conn.wsUrl, conn.token));
    let settled = false;

    const onOpenError = () => {
      if (settled) return;
      settled = true;
      reject(new Error(`Unable to connect to Gray at ${conn.wsUrl}`));
    };

    const onFirstMessage = (ev) => {
      if (settled) return;
      ws.removeEventListener("message", onFirstMessage);
      ws.removeEventListener("error", onOpenError);
      ws.removeEventListener("close", onOpenError);
      try {
        const greeting = JSON.parse(typeof ev.data === "string" ? ev.data : "");
        if (greeting.ok === false) {
          settled = true;
          ws.close();
          reject(new Error(greeting.error || "Gray rejected connection"));
          return;
        }
        settled = true;
        resolve({ ws, greeting });
      } catch (err) {
        settled = true;
        ws.close();
        reject(err);
      }
    };

    ws.addEventListener("message", onFirstMessage);
    ws.addEventListener("error", onOpenError);
    ws.addEventListener("close", onOpenError);
  });
}

export async function connectGray(options = {}) {
  const conn = readConnection(options);
  const { ws, greeting } = await openServeSocket(conn);
  return new GrayClient(conn, ws, greeting);
}
