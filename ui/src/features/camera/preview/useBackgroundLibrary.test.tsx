/** The background image library of the camera preview: loading, adding an image, failing to add. */
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type MockApi } from "../../../api";
import { connectedMock, resetAll } from "../../channels/testUtils";
import { pickOpenPath } from "../../settings/fileDialogs";
import { useBackgroundLibrary } from "./useBackgroundLibrary";

vi.mock("../../settings/fileDialogs", () => ({ pickOpenPath: vi.fn() }));
const pick = vi.mocked(pickOpenPath);

describe("useBackgroundLibrary", () => {
  let api: MockApi;

  beforeEach(async () => {
    api = await connectedMock();
    pick.mockReset();
  });

  afterEach(() => {
    vi.restoreAllMocks();
    resetAll();
  });

  it("loads the built-in images", async () => {
    const { result } = renderHook(() => useBackgroundLibrary());
    await waitFor(() => {
      expect(result.current.library.builtin.length).toBeGreaterThan(0);
    });
  });

  it("keeps an empty library when loading fails", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "cameraBackgrounds").mockRejectedValue(new Error("down"));
    const { result } = renderHook(() => useBackgroundLibrary());
    await waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
    expect(result.current.library).toEqual({ builtin: [], own: [] });
  });

  it("does nothing when the file picker is cancelled", async () => {
    pick.mockResolvedValue(null);
    const add = vi.spyOn(api, "cameraOwnBackgroundAdd");
    const { result } = renderHook(() => useBackgroundLibrary());
    let image: unknown = "unset";
    await act(async () => {
      image = await result.current.add();
    });
    expect(image).toBeNull();
    expect(add).not.toHaveBeenCalled();
    expect(result.current.addFailed).toBe(false);
  });

  it("adds the picked image to Yours", async () => {
    pick.mockResolvedValue("/pics/room.png");
    const { result } = renderHook(() => useBackgroundLibrary());
    await waitFor(() => {
      expect(result.current.library.builtin.length).toBeGreaterThan(0);
    });
    let image: Awaited<ReturnType<typeof result.current.add>> = null;
    await act(async () => {
      image = await result.current.add();
    });
    expect(image).not.toBeNull();
    expect(result.current.library.own).toContainEqual(image);
    expect(result.current.adding).toBe(false);
  });

  it("reports an image that cannot be used and clears it on the next try", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    pick.mockResolvedValue("/pics/notes.txt");
    const { result } = renderHook(() => useBackgroundLibrary());
    await waitFor(() => {
      expect(result.current.library.builtin.length).toBeGreaterThan(0);
    });
    const before = result.current.library.own.length;
    await act(async () => {
      expect(await result.current.add()).toBeNull();
    });
    expect(result.current.addFailed).toBe(true);
    expect(result.current.library.own).toHaveLength(before);
    expect(error).toHaveBeenCalledWith("Adding a background image failed", "invalidInput");
    expect(JSON.stringify(error.mock.calls)).not.toContain("notes.txt");

    pick.mockResolvedValue(null);
    await act(async () => {
      await result.current.add();
    });
    expect(result.current.addFailed).toBe(false);
  });

  it("logs an unexpected failure without its details", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    pick.mockResolvedValue("/pics/room.png");
    vi.spyOn(api, "cameraOwnBackgroundAdd").mockRejectedValue(new Error("secret path"));
    const { result } = renderHook(() => useBackgroundLibrary());
    await act(async () => {
      await result.current.add();
    });
    expect(error).toHaveBeenCalledWith("Adding a background image failed", "unexpected error");
    expect(result.current.addFailed).toBe(true);
  });
});
