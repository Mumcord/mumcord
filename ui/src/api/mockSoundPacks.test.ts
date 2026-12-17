import { describe, expect, it } from "vitest";
import { createMockApi } from "./mock";
import { soundPacksVariant } from "./mockSoundPacks";

describe("mock sound packs", () => {
  it("start with the bundled packs, plus Lo-fi Desk and two own sounds in the demo", async () => {
    const ready = createMockApi({ seed: "ready" });
    expect((await ready.soundPacksList()).map((pack) => pack.id)).toEqual([
      "retro-arcade",
      "calm",
      "lo-fi",
      "heeey",
    ]);
    expect((await ready.settingsGet()).soundPack).toBe("lo-fi");
    const demo = createMockApi({ seed: "demo" });
    const settings = await demo.settingsGet();
    expect(settings.soundPack).toBe("lo-fi-desk");
    expect(settings.customSounds.map((own) => own.fileName)).toEqual([
      "door-bell.ogg",
      "pling-soft.wav",
    ]);
  });

  it("keep the own sounds read-only in settings_update", async () => {
    const api = createMockApi({ seed: "demo" });
    const saved = await api.settingsUpdate({ ...(await api.settingsGet()), customSounds: [] });
    expect(saved.customSounds).toHaveLength(2);
  });

  it("refuse what the engine refuses", async () => {
    const api = createMockApi({ seed: "ready" });
    await expect(api.soundPackRemove("calm")).rejects.toThrow("cannot be removed");
    await expect(api.soundPackInstall()).rejects.toThrow("no pack was picked");
    await expect(api.customSoundSave("message", 0)).rejects.toThrow("no usable file");
    api.mock.setCustomSoundPick("tooLong");
    expect((await api.customSoundPick("t", "f"))?.problem).toEqual({ kind: "tooLong", ms: 4200 });
    await expect(api.customSoundSave("message", 0)).rejects.toThrow("no usable file");
    api.mock.setSoundPackPick("invalid");
    await api.soundPackPick("t", "f");
    await expect(api.soundPackInstall()).rejects.toThrow("no pack was picked");
  });

  it("read the screenshot variant from the address", () => {
    expect(soundPacksVariant("?mockSoundPacks=invalid")).toBe("invalid");
    expect(soundPacksVariant("")).toBe("default");
  });
});
