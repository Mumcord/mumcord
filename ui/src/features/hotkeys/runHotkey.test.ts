import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { runHotkey } from "./runHotkey";

const announce = vi.hoisted(() => vi.fn());
vi.mock("../../a11y", () => ({ announce }));

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  setApi(undefined);
});

describe("runHotkey", () => {
  it("'Stop reading aloud' does what Stop all does (spec 22 section 5.6)", async () => {
    const stop = vi.spyOn(api, "readAloudStopAll");
    await runHotkey({ kind: "stopReading" });
    expect(stop).toHaveBeenCalledOnce();
    expect(announce).toHaveBeenCalledWith("Reading stopped");
  });
});
