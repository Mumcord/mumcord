import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../api";
import { applyLanguage } from "../../i18n";
import { ReadingState } from "./ReadingState";

const announce = vi.hoisted(() => vi.fn());
vi.mock("../../a11y", () => ({ announce }));

let api: MockApi;

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  announce.mockClear();
});

afterEach(() => {
  setApi(undefined);
});

describe("ReadingState", () => {
  it("shows the pill with Skip and Stop all, and is no live region (FR-22.46)", () => {
    const { container } = render(<ReadingState mark={{ kind: "speaking" }} tabIndex={0} />);
    expect(screen.getByText("Reading aloud")).toBeVisible();
    expect(screen.getByRole("button", { name: "Skip this message" })).toHaveTextContent("Skip");
    expect(
      screen.getByRole("button", { name: "Stop reading aloud and clear the queue" }),
    ).toHaveTextContent("Stop all");
    expect(container.querySelector("[aria-live], [role='status']")).toBeNull();
  });

  it("skips and announces only the result", async () => {
    const skip = vi.spyOn(api, "readAloudSkip");
    render(<ReadingState mark={{ kind: "speaking" }} tabIndex={0} />);
    fireEvent.click(screen.getByRole("button", { name: "Skip this message" }));
    expect(skip).toHaveBeenCalledOnce();
    await waitFor(() => {
      expect(announce).toHaveBeenCalledWith("Skipped");
    });
  });

  it("stops all and says so", async () => {
    const stop = vi.spyOn(api, "readAloudStopAll");
    render(<ReadingState mark={{ kind: "speaking" }} tabIndex={0} />);
    fireEvent.click(screen.getByRole("button", { name: "Stop reading aloud and clear the queue" }));
    expect(stop).toHaveBeenCalledOnce();
    await waitFor(() => {
      expect(announce).toHaveBeenCalledWith("Reading stopped");
    });
  });

  it("shows the waiting line, with the count on the last one", () => {
    const { rerender } = render(<ReadingState mark={{ kind: "waiting", more: 0 }} tabIndex={0} />);
    expect(screen.getByText("Waiting to be read")).toBeVisible();
    rerender(<ReadingState mark={{ kind: "waiting", more: 1 }} tabIndex={0} />);
    expect(screen.getByText("Waiting to be read · 1 more in queue")).toBeVisible();
  });
});
