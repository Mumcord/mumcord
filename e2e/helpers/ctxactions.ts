// The context-action test script of testenv/ctxactions (spec 24, section 8.4): it adds menu
// entries to v15 through the server's Ice interface, records the clicks and is steered through a
// loopback control endpoint at the v15 port + 22.
import { join } from "node:path";
import { testenvDir } from "./paths.ts";
import { runOk } from "./run.ts";
import { ports } from "./testenv.ts";

export interface Entry {
  action: string;
  text: string;
  /** Places: 1 server, 2 channel, 4 person; bits can be combined. */
  context: number;
}

export interface Click {
  action: string;
  /** Name and session of the clicking user. */
  user: string;
  userSession: number;
  /** Target person (0 when none) and channel (-1 when none), as the server passes them. */
  session: number;
  channel: number;
}

const base = (): string => `http://127.0.0.1:${String(ports.v15 + 22)}`;

async function control<T>(method: "GET" | "POST", path: string, body?: object): Promise<T> {
  const response = await fetch(`${base()}${path}`, {
    method,
    headers: { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!response.ok) throw new Error(`ctxactions ${method} ${path}: ${String(response.status)}`);
  return (await response.json()) as T;
}

/** Starts the script (needs v15 up); it announces its default entries to every user. */
export async function start(): Promise<void> {
  await runOk(join(testenvDir, "ctxactions", "up.sh"), []);
}

/** Removes the script's container; also safe when `start` failed or never ran. */
export async function stop(): Promise<void> {
  await runOk(join(testenvDir, "ctxactions", "down.sh"), []);
}

export async function clicks(): Promise<Click[]> {
  return control<Click[]>("GET", "/clicks");
}

export async function clearClicks(): Promise<void> {
  await control("POST", "/clicks/clear");
}

/** Announces entries for one session, or for every connected user. */
export async function add(entries: readonly Entry[], session: number | null = null): Promise<void> {
  await control("POST", "/add", { entries, session });
}

/** Removes an entry from every user. */
export async function remove(action: string): Promise<void> {
  await control("POST", "/remove", { action });
}

/** Session of a connected user by name. */
export async function sessionOf(name: string): Promise<number> {
  const health = await control<{ users: { session: number; name: string }[] }>("GET", "/health");
  const user = health.users.find((u) => u.name === name);
  if (!user) throw new Error(`${name} is not connected to v15`);
  return user.session;
}
