import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type MockApi } from "../../../api";
import { applyLanguage } from "../../../i18n";
import { refreshIdentities } from "../../servers/store";
import { IdentitiesCard } from "./IdentitySection";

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

async function open() {
  render(<IdentitiesCard />);
  await screen.findByRole("list", { name: "Identities" });
  await screen.findByText("Default", { selector: "strong" });
}

const type = (label: string | RegExp, value: string) => {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
};

/** A second identity next to the seeded default one. */
async function addSecond() {
  await api.identityCreate("Second", "Second");
  await act(async () => {
    await refreshIdentities();
  });
}

describe("IdentitiesCard", () => {
  it("lists the identities with their fingerprint and says who uses them", async () => {
    await open();
    const list = screen.getByRole("list", { name: "Identities" });
    expect(within(list).getByText("Default", { selector: "strong" })).toBeTruthy();
    expect(within(list).getByText(/^Fingerprint [0-9A-F]{2}:/)).toBeTruthy();
    expect(screen.getByRole("note").textContent).toContain("Back up before you delete");
  });

  it("creates an identity and shows it in the list", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "New identity" }));
    type("Name on servers", "Work");
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Work", { selector: "strong" })).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("imports a file and confirms with its label", async () => {
    await open();
    vi.spyOn(window, "prompt").mockReturnValue("/home/me/laptop.p12");
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    const dialog = await screen.findByRole("dialog", { name: "Import identity" });
    expect(within(dialog).getByLabelText<HTMLInputElement>("Label").value).toBe("laptop");
    fireEvent.click(within(dialog).getByRole("button", { name: "Import…" }));
    expect(await screen.findByText('Identity "laptop" imported.')).toBeTruthy();
    expect(await screen.findByText("laptop", { selector: "strong" })).toBeTruthy();
  });

  it("does nothing when the import file dialog is cancelled", async () => {
    await open();
    const prompt = vi.spyOn(window, "prompt").mockReturnValue(null);
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    await waitFor(() => {
      expect(prompt).toHaveBeenCalled();
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows an error when the file dialog fails", async () => {
    await open();
    vi.spyOn(window, "prompt").mockImplementation(() => {
      throw new Error("no dialog");
    });
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("makes another identity the default", async () => {
    await open();
    await addSecond();
    fireEvent.click(await screen.findByRole("button", { name: "Set as default – Second" }));
    expect(await screen.findByText("Second is now the default identity.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Set as default – Second" })).toBeNull();
  });

  it("shows an error when setting the default fails", async () => {
    await open();
    await addSecond();
    vi.spyOn(api, "identitySetDefault").mockRejectedValue(new Error("db"));
    fireEvent.click(await screen.findByRole("button", { name: "Set as default – Second" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });

  it("renames an identity", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Rename Default" }));
    type("Label", "Home");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Home", { selector: "strong" })).toBeTruthy();
  });

  it("opens and closes the details", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Show details of Default" }));
    const dialog = await screen.findByRole("dialog", { name: "Identity Default" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("exports with a repeated password", async () => {
    await open();
    vi.spyOn(window, "prompt").mockReturnValue("/tmp/id.p12");
    const exportIdentity = vi.spyOn(api, "identityExport");
    fireEvent.click(screen.getByRole("button", { name: "Export Default" }));
    const dialog = await screen.findByRole("dialog", { name: "Export identity Default" });

    fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
    expect(within(dialog).getByText("Please enter a password.")).toBeTruthy();
    fireEvent.change(within(dialog).getByLabelText("Password"), { target: { value: "pw1" } });
    fireEvent.change(within(dialog).getByLabelText("Repeat password"), {
      target: { value: "pw2" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
    expect(within(dialog).getByText("The passwords do not match.")).toBeTruthy();
    expect(exportIdentity).not.toHaveBeenCalled();

    fireEvent.change(within(dialog).getByLabelText("Repeat password"), {
      target: { value: "pw1" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
    expect(await screen.findByText("Identity exported.")).toBeTruthy();
    expect(exportIdentity).toHaveBeenCalledWith(1, "/tmp/id.p12", "pw1");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("keeps the password dialog open when the export fails", async () => {
    await open();
    vi.spyOn(window, "prompt").mockReturnValue("/tmp/id.p12");
    vi.spyOn(api, "identityExport").mockRejectedValue(new Error("disk"));
    fireEvent.click(screen.getByRole("button", { name: "Export Default" }));
    const dialog = await screen.findByRole("dialog", { name: "Export identity Default" });
    fireEvent.change(within(dialog).getByLabelText("Password"), { target: { value: "pw" } });
    fireEvent.change(within(dialog).getByLabelText("Repeat password"), { target: { value: "pw" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Export" }));
    expect(await within(dialog).findByText("Something went wrong. Please try again.")).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("deletes an identity after its label is typed", async () => {
    await open();
    await addSecond();
    fireEvent.click(await screen.findByRole("button", { name: "Delete Second" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete the identity Second?" });
    fireEvent.change(within(dialog).getByLabelText("Type the identity label to confirm"), {
      target: { value: "Second" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Identity deleted.")).toBeTruthy();
    expect(screen.queryByText("Second", { selector: "strong" })).toBeNull();
  });

  it("starts a backup from the delete dialog", async () => {
    await open();
    await addSecond();
    vi.spyOn(window, "prompt").mockReturnValue("/tmp/second.p12");
    fireEvent.click(await screen.findByRole("button", { name: "Delete Second" }));
    fireEvent.click(await screen.findByRole("button", { name: "Back up first" }));
    expect(await screen.findByRole("dialog", { name: "Export identity Second" })).toBeTruthy();
  });

  it("opens the send-to-phone dialog", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Send to your phone…" }));
    expect(await screen.findByRole("dialog", { name: "Send to your phone" })).toBeTruthy();
  });
});
