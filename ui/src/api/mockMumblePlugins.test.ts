import { describe, expect, it, vi } from "vitest";
import { EngineError, createMockApi } from "./index";
import { mumblePluginsVariant } from "./mockMumblePlugins";

async function allowed() {
  const api = createMockApi({ connectDelayMs: 0 });
  await api.settingsUpdate({ ...(await api.settingsGet()), mumblePluginsAllowed: true });
  return api;
}

async function reason(call: Promise<unknown>): Promise<string> {
  const error: unknown = await call.then(
    () => null,
    (e: unknown) => e,
  );
  if (!(error instanceof EngineError)) throw new Error("the call did not fail");
  expect(error.code).toBe("mumblePlugin");
  return error.message;
}

describe("mock Mumble plugins", () => {
  it("is off by default and installs nothing while off", async () => {
    const api = createMockApi({ connectDelayMs: 0 });
    const overview = await api.mumblePluginsList();
    expect(overview.allowed).toBe(false);
    expect(overview.disabledForRun).toBe(false);
    expect(overview.plugins.map((p) => p.status)).toEqual(["off", "stoppedAfterCrash"]);
    expect(await reason(api.mumblePluginsPick("Install", "Mumble plugins"))).toBe("notAllowed");
    expect(await reason(api.mumblePluginsSetEnabled("radiosim", true))).toBe("notAllowed");
  });

  it("lists a running and a crashed plugin once allowed and tells the UI", async () => {
    const api = createMockApi({ connectDelayMs: 0 });
    const changed = vi.fn();
    api.on("mumblePluginsChanged", changed);
    await api.settingsUpdate({ ...(await api.settingsGet()), mumblePluginsAllowed: true });
    expect(changed).toHaveBeenCalledTimes(1);
    const { plugins } = await api.mumblePluginsList();
    expect(plugins.map((p) => [p.reportedName, p.reportedVersion, p.status])).toEqual([
      ["AFK mover", "1.2.0", "running"],
      ["Radio sim", "0.9.1", "stoppedAfterCrash"],
    ]);
    for (const plugin of plugins) expect(plugin.sha256).toMatch(/^[0-9a-f]{64}$/);
  });

  it("installs an inspected file only with its token, switched off", async () => {
    const api = await allowed();
    const candidate = await api.mumblePluginsPick("Install", "Mumble plugins");
    if (candidate === null) throw new Error("the mock picker always finds a file");
    expect(candidate.sha256).toMatch(/^[0-9a-f]{64}$/);
    expect(candidate.replaces).toBeNull();
    expect(await api.mumblePluginsInstall(candidate.token, false)).toBe(candidate.id);
    expect(await reason(api.mumblePluginsInstall(candidate.token, false))).toBe("unknownToken");
    const installed = (await api.mumblePluginsList()).plugins.find((p) => p.id === candidate.id);
    expect(installed).toMatchObject({ status: "off", enabled: false, reportedName: null });

    const again = await api.mumblePluginsPick("Install", "Mumble plugins");
    expect(again?.replaces?.sha256).toBe(candidate.sha256);
    if (again) await api.mumblePluginsCancel(again.token);
    expect(await reason(api.mumblePluginsInstall(again?.token ?? "", false))).toBe("unknownToken");
  });

  it("refuses a dropped file that is no plugin file", async () => {
    const api = await allowed();
    expect(await reason(api.mumblePluginsInspect("/home/zoe/notes.txt"))).toBe("unsupportedFile");
    const candidate = await api.mumblePluginsInspect("/home/zoe/libTeamTalk.so");
    expect(candidate).toMatchObject({ id: "teamtalk", fileName: "libTeamTalk.so" });
  });

  it("switches, reviews and removes plugins", async () => {
    const api = await allowed();
    await api.mumblePluginsSetEnabled("radiosim", true);
    await api.mumblePluginsSetEnabled("afkmover", false);
    expect((await api.mumblePluginsList()).plugins.map((p) => [p.status, p.enabled])).toEqual([
      ["off", false],
      ["running", true],
    ]);
    const review = await api.mumblePluginsApproveChanged("radiosim");
    expect(review.replaces).not.toBeNull();
    await api.mumblePluginsRemove("radiosim");
    expect(await reason(api.mumblePluginsRemove("radiosim"))).toBe("unknownPlugin");
    expect((await api.mumblePluginsList()).plugins.map((p) => p.id)).toEqual(["afkmover"]);
  });

  it("can be put into any state by a test", async () => {
    const api = await allowed();
    const [first] = (await api.mumblePluginsList()).plugins;
    if (first === undefined) throw new Error("the mock starts with plugins");
    api.mock.setMumblePlugins([{ ...first, status: "notResponding", enabled: false }]);
    api.mock.setMumblePluginsDisabledForRun(true);
    const overview = await api.mumblePluginsList();
    expect(overview.disabledForRun).toBe(true);
    expect(overview.plugins.map((p) => p.status)).toEqual(["notResponding"]);
    expect(await reason(api.mumblePluginsSetEnabled(first.id, true))).toBe("disabledForRun");
  });

  it("reads the variant from the address", () => {
    expect(mumblePluginsVariant("")).toBeNull();
    expect(mumblePluginsVariant("?mockMumblePlugins")).toBe("plugins");
    expect(mumblePluginsVariant("?mockMumblePlugins=states")).toBe("states");
    expect(mumblePluginsVariant("?seed=demo&mockMumblePlugins=noRun")).toBe("noRun");
    expect(mumblePluginsVariant("?mockMumblePlugins=nonsense")).toBe("plugins");
  });
});
