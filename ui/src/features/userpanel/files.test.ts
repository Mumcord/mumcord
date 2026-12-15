import { beforeEach, describe, expect, it, vi } from "vitest";

const dialog = vi.hoisted(() => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

import { pickImagePath, pickSavePath } from "./files";

describe("file pickers", () => {
  beforeEach(() => {
    dialog.open.mockReset();
    dialog.save.mockReset();
  });

  it("offers a single image file and returns its path", async () => {
    dialog.open.mockResolvedValue("/home/me/face.png");
    await expect(pickImagePath("Choose picture")).resolves.toBe("/home/me/face.png");
    expect(dialog.open).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Choose picture", multiple: false, directory: false }),
    );
  });

  it("returns null when the person cancels", async () => {
    dialog.open.mockResolvedValue(null);
    dialog.save.mockResolvedValue(null);
    await expect(pickImagePath("x")).resolves.toBeNull();
    await expect(pickSavePath("x", "id.p12")).resolves.toBeNull();
  });

  it("proposes a .p12 file name when saving the identity", async () => {
    dialog.save.mockResolvedValue("/tmp/id.p12");
    await expect(pickSavePath("Export", "id.p12")).resolves.toBe("/tmp/id.p12");
    expect(dialog.save).toHaveBeenCalledWith(
      expect.objectContaining({ title: "Export", defaultPath: "id.p12" }),
    );
  });
});
