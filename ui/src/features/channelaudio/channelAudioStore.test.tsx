import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { MockApi } from "../../api";
import { connectedMock, resetAll } from "../channels/testUtils";
import {
  useActiveAudioProfile,
  useChannelAudioProfile,
  useChannelAudioProfiles,
} from "./channelAudioStore";

const MUSIC = { musicQuality: true, lowLatency: null, bitrateKbps: 96 };
let api: MockApi;

afterEach(() => {
  resetAll();
  vi.restoreAllMocks();
});

describe("channel audio profile store", () => {
  it("loads the profiles of a server once it is shown and follows changes", async () => {
    api = await connectedMock({ bindStore: true });
    await api.channelAudioProfileSet(1, 2, MUSIC);
    const { result } = renderHook(() => useChannelAudioProfile(1, 2));
    await waitFor(() => {
      expect(result.current).toEqual(MUSIC);
    });
    await act(() => api.channelAudioProfileSet(1, 2, null));
    expect(result.current).toBeNull();
  });

  it("has no profiles without a server", () => {
    const { result } = renderHook(() => useChannelAudioProfiles(null));
    expect(result.current.size).toBe(0);
  });

  it("forgets a server's profiles when it disconnects", async () => {
    api = await connectedMock({ bindStore: true });
    await api.channelAudioProfileSet(1, 2, MUSIC);
    const { result } = renderHook(() => useChannelAudioProfile(1, 2));
    await waitFor(() => {
      expect(result.current).toEqual(MUSIC);
    });
    await act(() => api.disconnect(1));
    await waitFor(() => {
      expect(result.current).toBeNull();
    });
  });

  it("keeps working when loading the profiles fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    api = await connectedMock({ bindStore: true });
    vi.spyOn(api, "channelAudioProfiles").mockRejectedValue(new Error("not connected"));
    const { result } = renderHook(() => useChannelAudioProfile(1, 2));
    await waitFor(() => {
      expect(warn).toHaveBeenCalled();
    });
    expect(result.current).toBeNull();
  });

  it("reports the profile in effect and logs when it cannot be read", async () => {
    const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
    api = await connectedMock({ bindStore: true });
    vi.spyOn(api, "activeAudioProfile").mockRejectedValue(new Error("no"));
    const { result } = renderHook(() => useActiveAudioProfile());
    expect(result.current).toBeNull();
    await waitFor(() => {
      expect(log).toHaveBeenCalled();
    });
  });
});
