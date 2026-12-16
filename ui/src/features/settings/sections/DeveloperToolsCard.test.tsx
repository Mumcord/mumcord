import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import {
  reloadDevToolsUnlocked,
  setDevToolsUnlocked,
  useDevToolsUnlocked,
} from "../../inspector/devTools";
import { DeveloperToolsCard } from "./PacketInspectorSection";

let api: MockApi;

function Probe() {
  return <p data-testid="unlocked">{String(useDevToolsUnlocked())}</p>;
}

beforeEach(async () => {
  await applyLanguage("en");
  api = createMockApi();
  setApi(api);
  setDevToolsUnlocked(true);
  vi.spyOn(console, "error").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.restoreAllMocks();
  setDevToolsUnlocked(false);
  reloadDevToolsUnlocked();
  setApi(undefined);
});

describe("DeveloperToolsCard", () => {
  it("opens the packet inspector", async () => {
    const open = vi.spyOn(api, "packetInspectorOpen").mockResolvedValue(null);
    render(<DeveloperToolsCard />);
    fireEvent.click(screen.getByRole("button", { name: "Open packet inspector" }));
    await waitFor(() => {
      expect(open).toHaveBeenCalled();
    });
    expect(screen.getByRole("status").textContent).toBe("");
  });

  it("tells the user when the inspector cannot be opened", async () => {
    vi.spyOn(api, "packetInspectorOpen").mockRejectedValue(new Error("no window"));
    render(<DeveloperToolsCard />);
    fireEvent.click(screen.getByRole("button", { name: "Open packet inspector" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("hides the developer tools again when the switch is turned off", () => {
    render(
      <>
        <Probe />
        <DeveloperToolsCard />
      </>,
    );
    expect(screen.getByTestId("unlocked").textContent).toBe("true");
    fireEvent.click(screen.getByRole("switch", { name: "Developer tools" }));
    expect(screen.getByTestId("unlocked").textContent).toBe("false");
  });
});
