import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, EngineError, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { PttKeyCapture } from "./PttKeyCapture";

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  setApi(undefined);
});

function setup(current: string | null = null, mouseAllowed = false) {
  const onCaptured = vi.fn();
  render(<PttKeyCapture current={current} mouseAllowed={mouseAllowed} onCaptured={onCaptured} />);
  return { onCaptured, button: screen.getByRole("button", { name: /^(Set|Change) key/ }) };
}

describe("PttKeyCapture", () => {
  it("warns that nobody can be heard while no key is set", () => {
    setup();
    expect(screen.getByText("Set a key, otherwise nobody can hear you.")).toBeTruthy();
  });

  it("listens for a key, hands it to the engine and reports what the engine returns", async () => {
    const capture = vi.spyOn(api, "pttCaptureKey").mockResolvedValue("F13");
    const { button, onCaptured } = setup();
    fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("true");
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    await waitFor(() => {
      expect(onCaptured).toHaveBeenCalledWith("F13");
    });
    expect(capture).toHaveBeenCalledWith("F13");
    expect(button.getAttribute("aria-pressed")).toBe("false");
  });

  it("stops listening on Escape, a second click or when the focus leaves", () => {
    const { button } = setup("F13");
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "Escape" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    fireEvent.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button);
    fireEvent.blur(button);
    expect(button.getAttribute("aria-pressed")).toBe("false");
  });

  it("shows a mouse button by its name and accepts it while listening when allowed", async () => {
    vi.spyOn(api, "pttCaptureKey").mockImplementation((key) => Promise.resolve(key));
    const { button, onCaptured } = setup("Mouse4", true);
    expect(screen.getByText("Mouse button 4 (back)")).toBeTruthy();
    fireEvent.click(button);
    expect(button).toHaveTextContent("Press a key or a mouse button");
    fireEvent.mouseDown(button, { button: 1 });
    await waitFor(() => {
      expect(onCaptured).toHaveBeenCalledWith("MouseMiddle");
    });
  });

  it("ignores mouse buttons when they are not allowed", () => {
    const capture = vi.spyOn(api, "pttCaptureKey");
    const { button } = setup("F13", false);
    fireEvent.click(button);
    fireEvent.mouseDown(button, { button: 1 });
    expect(capture).not.toHaveBeenCalled();
  });

  it("explains a key the engine rejects", async () => {
    vi.spyOn(api, "pttCaptureKey").mockRejectedValue(new EngineError("invalidInput", "bad"));
    const { button, onCaptured } = setup();
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    expect(await screen.findByText(/That key cannot be used/)).toBeTruthy();
    expect(onCaptured).not.toHaveBeenCalled();
  });

  it("explains a shortcut the desktop did not confirm", async () => {
    vi.spyOn(api, "pttCaptureKey").mockRejectedValue(new EngineError("shortcutNotConfirmed", "no"));
    const { button } = setup();
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    expect(await screen.findByText(/The desktop didn't confirm the shortcut/)).toBeTruthy();
  });

  it("shows any other failure in plain words", async () => {
    vi.spyOn(api, "pttCaptureKey").mockRejectedValue(new Error("boom"));
    const { button } = setup();
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("can cancel the wait for the desktop dialog, and then shows no error", async () => {
    let fail: (error: Error) => void = () => undefined;
    vi.spyOn(api, "pttCaptureKey").mockReturnValue(
      new Promise((_resolve, reject) => {
        fail = reject;
      }),
    );
    const cancel = vi.spyOn(api, "pttCaptureCancel").mockResolvedValue(null);
    const { button } = setup();
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    expect(await screen.findByText(/Confirm the shortcut in your desktop's dialog/)).toBeTruthy();

    // Clicking the busy button does nothing; Escape cancels.
    fireEvent.click(button);
    fireEvent.keyDown(button, { key: "Escape" });
    expect(cancel).toHaveBeenCalledTimes(1);
    await act(async () => {
      fail(new EngineError("shortcutNotConfirmed", "cancelled"));
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Set key" })).toBeTruthy();
    });
    expect(screen.getByRole("alert").textContent).toBe("");
  });

  it("cancels the pending desktop dialog with the Cancel button and when the section goes away", async () => {
    vi.spyOn(api, "pttCaptureKey").mockReturnValue(new Promise(() => undefined));
    const cancel = vi.spyOn(api, "pttCaptureCancel").mockResolvedValue(null);
    const onCaptured = vi.fn();
    const { unmount } = render(
      <PttKeyCapture current={null} mouseAllowed={false} onCaptured={onCaptured} />,
    );
    const button = screen.getByRole("button", { name: "Set key" });
    fireEvent.click(button);
    fireEvent.keyDown(button, { code: "F13", key: "F13" });
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalledTimes(1);
    unmount();
    expect(cancel).toHaveBeenCalledTimes(2);
  });
});
