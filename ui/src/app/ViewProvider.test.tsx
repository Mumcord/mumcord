import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createMockApi, setApi } from "../api";
import { PreferencesProvider } from "./PreferencesProvider";
import { useView } from "./view";
import { ViewProvider } from "./ViewProvider";

function SharingLink() {
  const view = useView();
  return (
    <>
      <button type="button" onClick={view.finishWizard}>
        Finish
      </button>
      <button type="button" onClick={view.openSharingSettings}>
        Open
      </button>
      <output data-testid="view">{`${String(view.overlay)} ${String(view.settingsSection)}`}</output>
    </>
  );
}

beforeEach(() => {
  setApi(createMockApi());
});

afterEach(() => {
  setApi(undefined);
});

describe("ViewProvider", () => {
  it("opens the settings on the Sharing page for link previews and embeds (#1118)", () => {
    render(
      <PreferencesProvider>
        <ViewProvider>
          <SharingLink />
        </ViewProvider>
      </PreferencesProvider>,
    );
    // Settings open only on the main screen.
    fireEvent.click(screen.getByRole("button", { name: "Finish" }));
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    expect(screen.getByTestId("view")).toHaveTextContent("settings sharing");
  });
});
