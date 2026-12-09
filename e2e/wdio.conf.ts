import { globSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { browser } from "@wdio/globals";
import {
  capabilities,
  driverPort,
  prepareFresh,
  profile,
  stopDriver,
  withTimeout,
  type AppId,
} from "./helpers/app.ts";
import { browserB, browserC, runningB, runningC, stopB, stopC } from "./helpers/apps.ts";
import { saveFailureLogs } from "./helpers/failure-logs.ts";
import { netsim, relayenv } from "./helpers/index.ts";
import { artifactsDir } from "./helpers/paths.ts";

const e2eDir = dirname(fileURLToPath(import.meta.url));
const allSpecs = "specs/**/*.e2e.ts";

/**
 * Spec files of one shard (1-based) from shards.json, so CI can split the suite over parallel
 * jobs. Fails when the file and the specs on disk disagree: a new spec missing from every shard
 * would otherwise silently never run in CI.
 */
function shardSpecs(shard: string): string[] {
  const { shards } = JSON.parse(readFileSync(join(e2eDir, "shards.json"), "utf8")) as {
    shards: string[][];
  };
  const listed = shards.flat();
  const onDisk = globSync(allSpecs, { cwd: e2eDir }).sort();
  const missing = onDisk.filter((f) => !listed.includes(f));
  const stale = listed.filter((f, i) => !onDisk.includes(f) || listed.indexOf(f) !== i);
  if (missing.length > 0 || stale.length > 0) {
    throw new Error(
      `e2e/shards.json is out of date. Not in any shard: [${missing.join(", ")}]; ` +
        `unknown or duplicate: [${stale.join(", ")}]`,
    );
  }
  const index = Number(shard);
  if (!Number.isInteger(index) || index < 1 || index > shards.length) {
    throw new Error(`MUMCORD_E2E_SHARD must be 1..${String(shards.length)}, got "${shard}"`);
  }
  return shards[index - 1].map((f) => `./${f}`);
}

const shard = process.env.MUMCORD_E2E_SHARD;

// Seconds per passed spec file of this run, written to e2e/artifacts/spec-durations.json at the
// end; CI uploads it per shard and `scripts/e2e-shards.js --measure` balances the shards with it.
const workerStarted = new Map<string, number>();
const durations: Record<string, number> = {};

// In CI a failed spec file runs once more at the end of the shard (#1043), so one flaky spec does
// not turn the shard red. Local runs keep failing at once, which is what you want while debugging.
const specFileRetries = process.env.CI ? 1 : 0;
// Spec files that failed and are queued for a retry; passing on the retry marks them flaky.
const retried = new Set<string>();

function specName(spec: string): string {
  const path = spec.startsWith("file:") ? fileURLToPath(spec) : spec;
  return relative(e2eDir, path).split(sep).join("/");
}

// Each spec file = one worker = one fresh install (new profile, empty keyring, and no app or
// driver process left over from the previous spec – see killStrays). Specs run one at a
// time because they share the test servers, the keyring and the netsim ports.
export const config: WebdriverIO.Config = {
  runner: "local",
  hostname: "127.0.0.1",
  port: driverPort,
  specs: shard ? shardSpecs(shard) : [`./${allSpecs}`],
  maxInstances: 1,
  specFileRetries,
  specFileRetriesDeferred: true,
  capabilities: [capabilities()],
  logLevel: "warn",
  waitforTimeout: 15_000,
  connectionRetryTimeout: 120_000,
  connectionRetryCount: 1,
  framework: "mocha",
  mochaOpts: { ui: "bdd", timeout: 180_000 },
  reporters: ["spec"],

  onWorkerStart: (cid) => {
    workerStarted.set(cid, Date.now());
  },

  // `retries` is the number of retries left for these specs.
  onWorkerEnd: (cid, exitCode, specs, retries) => {
    const started = workerStarted.get(cid);
    for (const spec of specs) {
      const file = specName(spec);
      if (exitCode !== 0) {
        if (retries > 0) retried.add(file);
        continue;
      }
      // A GitHub annotation keeps the flaky spec visible on the green run.
      if (retried.has(file)) console.log(`::warning file=e2e/${file}::Flaky: passed only on retry`);
      if (started !== undefined) durations[file] = Math.round((Date.now() - started) / 100) / 10;
    }
  },

  // The relay environment outlives the spec files that share it (helpers/relayenv.ts).
  onComplete: async () => {
    mkdirSync(artifactsDir, { recursive: true });
    writeFileSync(
      join(artifactsDir, "spec-durations.json"),
      JSON.stringify({ shard: shard ?? null, seconds: durations }, null, 2) + "\n",
    );
    await relayenv.stopRelay();
  },

  beforeSession: async () => {
    await prepareFresh();
  },

  afterTest: async (test, _context, { passed }) => {
    if (passed) return;
    mkdirSync(artifactsDir, { recursive: true });
    const name = `${test.parent} ${test.title}`.replace(/[^\w-]+/g, "_").slice(0, 120);
    // Best effort: after a hang the session may be dead, and every command would wait for
    // connectionRetryTimeout.
    const sessions: [string, WebdriverIO.Browser, AppId][] = [[name, browser, "a"]];
    if (runningB()) sessions.push([`${name}-B`, browserB(), "b"]);
    if (runningC()) sessions.push([`${name}-C`, browserC(), "c"]);
    for (const [file, session, id] of sessions) {
      try {
        await withTimeout(
          session.saveScreenshot(join(artifactsDir, `${file}.png`)),
          10_000,
          "screenshot",
        );
        writeFileSync(
          join(artifactsDir, `${file}.html`),
          await withTimeout(session.getPageSource(), 10_000, "page source"),
        );
      } catch (e) {
        console.warn(`[e2e] no failure screenshot/page source for ${file}: ${String(e)}`);
      }
      try {
        saveFailureLogs(profile(id), artifactsDir, file);
      } catch (e) {
        console.warn(`[e2e] no diagnostic logs for ${file}: ${String(e)}`);
      }
    }
  },

  afterSession: async () => {
    // Instance A must be stopped even when B's or C's cleanup fails.
    await stopC().catch((e: unknown) => {
      console.warn(`[e2e] stopping instance C failed: ${String(e)}`);
    });
    await stopB().catch((e: unknown) => {
      console.warn(`[e2e] stopping instance B failed: ${String(e)}`);
    });
    netsim.stop();
    await stopDriver();
  },
};
