import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { ThresholdMeter } from "./ThresholdMeter";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

describe("ThresholdMeter", () => {
  it("shows the threshold and reports slider changes", () => {
    const onChange = vi.fn();
    render(<ThresholdMeter value={-30} onChange={onChange} />);
    expect(screen.getByText("-30 dBFS")).toBeTruthy();
    fireEvent.change(screen.getByRole("slider", { name: "Voice activation threshold" }), {
      target: { value: "-42" },
    });
    expect(onChange).toHaveBeenCalledWith(-42);
  });

  it("follows the live microphone level", () => {
    render(<ThresholdMeter value={-30} onChange={vi.fn()} />);
    expect(
      screen.getByRole("meter", { name: "Microphone level" }).getAttribute("aria-valuenow"),
    ).toBe("0");
    act(() => {
      api.mock.emit("micLevel", { level: 0.5 });
    });
    expect(
      screen.getByRole("meter", { name: "Microphone level" }).getAttribute("aria-valuenow"),
    ).toBe("50");
  });

  it("measures once, then stops playback of the recording and resets the meter", () => {
    const start = vi.spyOn(api, "micTestStart").mockResolvedValue(null);
    const stop = vi.spyOn(api, "micTestStop").mockResolvedValue(null);
    render(<ThresholdMeter value={-30} onChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Show live level" }));
    expect(start).toHaveBeenCalledWith(null);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: /Measuring/ }).disabled).toBe(
      true,
    );

    act(() => {
      api.mock.emit("micLevel", { level: 0.8 });
      api.mock.emit("micTestPhaseChanged", { phase: "recording" });
    });
    expect(stop).not.toHaveBeenCalled();

    act(() => {
      api.mock.emit("micTestPhaseChanged", { phase: "playing" });
    });
    expect(stop).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("meter").getAttribute("aria-valuenow")).toBe("0");
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "Show live level" }).disabled,
    ).toBe(false);
  });

  it("ignores test phases it did not ask for", () => {
    const stop = vi.spyOn(api, "micTestStop").mockResolvedValue(null);
    render(<ThresholdMeter value={-30} onChange={vi.fn()} />);
    act(() => {
      api.mock.emit("micTestPhaseChanged", { phase: "playing" });
    });
    expect(stop).not.toHaveBeenCalled();
  });

  it("lets the user try again when the measurement cannot start", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    vi.spyOn(api, "micTestStart").mockRejectedValue(new Error("no microphone"));
    render(<ThresholdMeter value={-30} onChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Show live level" }));
    expect(
      await screen.findByRole<HTMLButtonElement>("button", { name: "Show live level" }),
    ).toHaveProperty("disabled", false);
  });

  it("stops a running measurement when the view is left", () => {
    const stop = vi.spyOn(api, "micTestStop").mockResolvedValue(null);
    vi.spyOn(api, "micTestStart").mockResolvedValue(null);
    const { unmount } = render(<ThresholdMeter value={-30} onChange={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Show live level" }));
    unmount();
    expect(stop).toHaveBeenCalledTimes(1);
  });
});
