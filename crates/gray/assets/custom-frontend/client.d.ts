export interface GrayConnection {
  wsUrl: string;
  httpUrl: string;
  token: string;
}

export interface ServeGreeting {
  type: "serve";
  serve: number;
  version: string;
  env_id: string;
  boot: string;
  near: boolean;
  home?: string | null;
}

export interface SessionSummary {
  id: string;
  cwd: string;
  title?: string | null;
  model?: string | null;
  updated_at?: number;
  created_at?: number;
  [key: string]: unknown;
}

export interface SessionsResponse {
  ok: true;
  sessions: SessionSummary[];
  open: Record<string, boolean>;
  asking: string[];
}

export interface AttachOptions {
  cwd?: string;
  session?: string | null;
  chat?: string | null;
  after?: number | null;
  client?: string;
  env?: Record<string, string> | null;
}

export interface ProtocolRow {
  protocol?: number;
  seq?: number;
  session_id?: string | null;
  req?: unknown;
  turn_id?: string | null;
  type: string;
  [key: string]: unknown;
}

export type Unsubscribe = () => void;

export function readConnection(overrides?: Partial<GrayConnection>): GrayConnection;

export function connectGray(options?: Partial<GrayConnection>): Promise<GrayClient>;

export class GrayChat {
  readonly conn: GrayConnection;
  cwd: string;
  sessionId: string | null;
  chatId: string | null;
  lastN: number | null;
  clientId: string;
  attached: boolean;
  running: boolean;
  hello: ProtocolRow | null;
  readonly asks: Map<number, unknown>;
  readonly ready: Promise<GrayChat>;

  constructor(conn: GrayConnection, opts?: AttachOptions);
  on(event: string, fn: (payload: any) => void): Unsubscribe;
  send(row: Record<string, unknown>): Promise<ProtocolRow>;
  prompt(text: string, attachments?: string[]): Promise<ProtocolRow>;
  steer(text: string, attachments?: string[]): Promise<ProtocolRow>;
  command(line: string, pick?: string): Promise<ProtocolRow>;
  interrupt(steer?: unknown): Promise<ProtocolRow>;
  approve(askId: number, answers: Record<string, string[]>): Promise<ProtocolRow>;
  status(): Promise<ProtocolRow>;
  listCommands(): Promise<ProtocolRow>;
  listModels(opts?: { live?: boolean; provider?: string }): Promise<ProtocolRow>;
  setModel(opts: {
    provider?: string;
    model?: string;
    parts?: Record<string, string>;
    effort?: string;
    fast?: boolean;
  }): Promise<ProtocolRow>;
  jobs(): Promise<ProtocolRow>;
  stopJob(job: string): Promise<ProtocolRow>;
  rewind(opts: { text: string; skip?: number; files?: string[]; ask?: boolean }): Promise<ProtocolRow>;
  again(): void;
  renew(): void;
  end(): void;
  close(): void;
}

export class GrayClient {
  readonly conn: GrayConnection;
  greeting: ServeGreeting;

  call<T = Record<string, unknown>>(op: string, params?: Record<string, unknown>): Promise<T>;
  rpc<T = Record<string, unknown>>(op: string, params?: Record<string, unknown>): Promise<T>;
  fileUrl(cwd: string, path: string): string;
  sessions(limit?: number): Promise<SessionsResponse>;
  held(): Promise<{ ok: true; held: Array<{ session: string; cwd: string }> }>;
  folders(path?: string): Promise<{ ok: true; path: string; folders: string[] }>;
  files(cwd: string, open?: string[]): Promise<{ ok: true; files: Array<{ path: string; name: string; depth: number; folder: boolean }> }>;
  names(cwd: string): Promise<{ ok: true; names: string[] }>;
  read(cwd: string, path: string): Promise<{ ok: true; text?: string; picture?: string; nothing?: string }>;
  tree(cwd: string): Promise<{ ok: true; tree: string | null }>;
  diff(cwd: string, from?: string): Promise<{ ok: true; diff: string | null; branch: string | null; top: string | null }>;
  subagents(opts?: { stamp?: string; busy?: boolean }): Promise<{ ok: true; stamp?: string; entries?: unknown[] }>;
  subagent(opts: { owner: string; run: string; stop?: boolean; text?: string; files?: string[] }): Promise<{ ok: true }>;
  rename(session: string, title: string): Promise<{ ok: true; title: string }>;
  export(session: string): Promise<{ ok: true; markdown: string }>;
  fork(session: string): Promise<{ ok: true; session: string }>;
  put(opts: { key: string; name: string; data: string; at?: number }): Promise<{ ok: true; path: string }>;
  query(cwd: string, requests?: Record<string, unknown>[], plugins?: boolean): Promise<{ ok: true; hello: ProtocolRow; answers: ProtocolRow[] }>;
  attach(opts?: AttachOptions): GrayChat;
  watchSessions(intervalMs: number, onUpdate: (data: SessionsResponse) => void): Unsubscribe;
  close(): void;
}
