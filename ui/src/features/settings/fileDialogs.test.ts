import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi } from "../../api";

const dialog = vi.hoisted(() => ({ save: vi.fn(), open: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import { pickOpenPath, pickSavePath } from "./fileDialogs";

const zip = { name: "Zip archive", extensions: ["zip"] };

function useTauriApi() {
  setApi({ ...createMockApi(), kind: "tauri" });
}

beforeEach(() => {
  dialog.save.mockReset();
  dialog.open.mockReset();
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("file dialogs in the browser (mock engine)", () => {
  beforeEach(() => {
    setApi(createMockApi());
  });

  it("asks for a save path with a prompt and trims the answer", async () => {
    const prompt = vi.spyOn(window, "prompt").mockReturnValue("  /tmp/out.zip  ");
    expect(await pickSavePath("reports.zip", zip, "Save")).toBe("/tmp/out.zip");
    expect(prompt).toHaveBeenCalledWith("Save", "reports.zip");
  });

  it("treats a cancelled or empty prompt as no path", async () => {
    const prompt = vi.spyOn(window, "prompt");
    prompt.mockReturnValueOnce(null);
    expect(await pickSavePath("reports.zip", zip, "Save")).toBeNull();
    prompt.mockReturnValueOnce("   ");
    expect(await pickOpenPath(zip, "Open")).toBeNull();
  });

  it("suggests an identity file name for the open prompt", async () => {
    const prompt = vi.spyOn(window, "prompt").mockReturnValue("/id.p12");
    expect(await pickOpenPath({ name: "Identity", extensions: ["p12"] }, "Import")).toBe("/id.p12");
    expect(prompt).toHaveBeenCalledWith("Import", "identity.p12");
  });
});

describe("file dialogs in the app (native dialogs)", () => {
  beforeEach(useTauriApi);

  it("offers the name without its extension and adds the extension when it is missing", async () => {
    dialog.save.mockResolvedValue("/home/me/backup");
    expect(await pickSavePath("backup.zip", zip, "Save")).toBe("/home/me/backup.zip");
    expect(dialog.save).toHaveBeenCalledWith({
      title: "Save",
      defaultPath: "backup",
      filters: [zip],
    });
  });

  it("keeps a path that already has a known extension, in any case", async () => {
    dialog.save.mockResolvedValue("/home/me/BACKUP.ZIP");
    expect(await pickSavePath("backup.zip", zip, "Save")).toBe("/home/me/BACKUP.ZIP");
  });

  it("returns null when the native dialog is cancelled", async () => {
    dialog.save.mockResolvedValue(null);
    expect(await pickSavePath("backup.zip", zip, "Save")).toBeNull();
  });

  it("does not touch the path when the filter has no extension", async () => {
    dialog.save.mockResolvedValue("/home/me/notes");
    expect(await pickSavePath("notes", { name: "Any", extensions: [] }, "Save")).toBe(
      "/home/me/notes",
    );
  });

  it("opens a single existing file", async () => {
    dialog.open.mockResolvedValue("/home/me/id.p12");
    expect(await pickOpenPath(zip, "Open")).toBe("/home/me/id.p12");
    expect(dialog.open).toHaveBeenCalledWith({
      title: "Open",
      multiple: false,
      directory: false,
      filters: [zip],
    });
  });
});
