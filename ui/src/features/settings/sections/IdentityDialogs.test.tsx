import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockApi, setApi, type Identity, type MockApi, type SavedServer } from "../../../api";
import { applyLanguage } from "../../../i18n";
import {
  CreateIdentityDialog,
  DeleteIdentityDialog,
  IdentityDetailsDialog,
  ImportIdentityDialog,
  RenameIdentityDialog,
} from "./IdentityDialogs";

let api: MockApi;

const identity = (id: number, label: string, isDefault = false): Identity => ({
  id,
  label,
  name: `${label} cert`,
  certHash: "4fa29c00112233445566778899aabbccddeeff00",
  addedAt: "2026-03-04T10:00:00Z",
  isDefault,
  serverIds: [],
});

const server = (id: number, label: string, identityId: number | null): SavedServer => ({
  id,
  label,
  address: `${label}.example`,
  port: 64738,
  username: "me",
  hasPassword: false,
  saveHistory: true,
  alwaysConnectAtStart: false,
  wasVoiceServerAtQuit: false,
  notificationsMuted: false,
  groupMentionsMuted: false,
  themeId: null,
  identityId,
  p2pModeOverride: null,
});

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

const type = (label: string | RegExp, value: string) => {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
};

describe("CreateIdentityDialog", () => {
  it("asks for a name and a label before it creates anything", () => {
    const create = vi.spyOn(api, "identityCreate");
    render(<CreateIdentityDialog onCancel={vi.fn()} onDone={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a name.");
    type("Name on servers", "   ");
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a name.");
    expect(create).not.toHaveBeenCalled();
  });

  it("copies the name into an empty label, then creates the trimmed identity", async () => {
    const create = vi.spyOn(api, "identityCreate");
    const onDone = vi.fn();
    render(<CreateIdentityDialog onCancel={vi.fn()} onDone={onDone} />);
    type("Name on servers", " Tobi ");
    expect(screen.getByLabelText<HTMLInputElement>("Label").value).toBe(" Tobi ");
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await waitFor(() => {
      expect(onDone).toHaveBeenCalled();
    });
    expect(create).toHaveBeenCalledWith("Tobi", "Tobi");
  });

  it("requires a label when the user cleared it", () => {
    render(<CreateIdentityDialog onCancel={vi.fn()} onDone={vi.fn()} />);
    type("Name on servers", "Tobi");
    type("Label", "  ");
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a label.");
  });

  it("shows the failure in plain words and allows another try", async () => {
    vi.spyOn(api, "identityCreate").mockRejectedValue(new Error("keyring locked"));
    const onDone = vi.fn();
    render(<CreateIdentityDialog onCancel={vi.fn()} onDone={onDone} />);
    type("Name on servers", "Tobi");
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
    expect(onDone).not.toHaveBeenCalled();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Create" }).disabled).toBe(false);
  });

  it("cancels with the button and with Escape", () => {
    const onCancel = vi.fn();
    render(<CreateIdentityDialog onCancel={onCancel} onDone={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(onCancel).toHaveBeenCalledTimes(2);
  });

  it("keeps Tab inside the dialog", () => {
    render(<CreateIdentityDialog onCancel={vi.fn()} onDone={vi.fn()} />);
    const create = screen.getByRole("button", { name: "Create" });
    create.focus();
    fireEvent.keyDown(create, { key: "Tab" });
    expect(document.activeElement).toBe(screen.getByLabelText("Name on servers"));
    fireEvent.keyDown(screen.getByLabelText("Name on servers"), { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(create);
  });
});

describe("ImportIdentityDialog", () => {
  it("keeps the engine's default label when the user did not edit it, and sends no empty password", async () => {
    const imp = vi.spyOn(api, "identityImport");
    const onDone = vi.fn();
    render(
      <ImportIdentityDialog
        path="/home/me/work.p12"
        defaultLabel="work"
        onCancel={vi.fn()}
        onDone={onDone}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    await waitFor(() => {
      expect(onDone).toHaveBeenCalled();
    });
    expect(imp).toHaveBeenCalledWith("/home/me/work.p12", null, null);
  });

  it("sends the password and an edited label", async () => {
    const imp = vi.spyOn(api, "identityImport");
    render(
      <ImportIdentityDialog
        path="/home/me/work.p12"
        defaultLabel="work"
        onCancel={vi.fn()}
        onDone={vi.fn()}
      />,
    );
    type(/File password/, "secret");
    type("Label", " Office ");
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    await waitFor(() => {
      expect(imp).toHaveBeenCalledWith("/home/me/work.p12", "secret", "Office");
    });
  });

  it("requires a label and explains a wrong password", async () => {
    vi.spyOn(api, "identityImport").mockRejectedValue(
      Object.assign(new Error("bad"), { code: "wrongPassword" }),
    );
    render(
      <ImportIdentityDialog path="/x.p12" defaultLabel="x" onCancel={vi.fn()} onDone={vi.fn()} />,
    );
    type("Label", " ");
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a label.");
    type("Label", "x");
    fireEvent.click(screen.getByRole("button", { name: "Import…" }));
    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).not.toBe("");
    });
  });
});

describe("RenameIdentityDialog", () => {
  it("renames with the trimmed label", async () => {
    const rename = vi.spyOn(api, "identityRename").mockResolvedValue(identity(2, "New"));
    const onDone = vi.fn();
    render(
      <RenameIdentityDialog identity={identity(2, "Old")} onCancel={vi.fn()} onDone={onDone} />,
    );
    expect(screen.getByLabelText<HTMLInputElement>("Label").value).toBe("Old");
    type("Label", " New ");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(onDone).toHaveBeenCalled();
    });
    expect(rename).toHaveBeenCalledWith(2, "New");
  });

  it("refuses an empty label and shows a failed rename", async () => {
    vi.spyOn(api, "identityRename").mockRejectedValue(new Error("db"));
    render(
      <RenameIdentityDialog identity={identity(2, "Old")} onCancel={vi.fn()} onDone={vi.fn()} />,
    );
    type("Label", " ");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(screen.getByRole("alert").textContent).toBe("Enter a label.");
    type("Label", "Next");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
  });
});

describe("IdentityDetailsDialog", () => {
  it("shows the fingerprint, the servers that use it and the default badge", () => {
    const onCancel = vi.fn();
    render(
      <IdentityDetailsDialog
        identity={identity(1, "Main", true)}
        servers={[server(1, "alpha", null), server(2, "beta", 1), server(3, "gamma", 9)]}
        onCancel={onCancel}
      />,
    );
    expect(screen.getByText(/^4F:A2:9C:00:11/)).toBeTruthy();
    expect(screen.getByText("Main cert")).toBeTruthy();
    expect(screen.getByText("alpha, beta")).toBeTruthy();
    expect(screen.getByText("Default")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onCancel).toHaveBeenCalled();
  });

  it("says when no server uses the identity", () => {
    render(
      <IdentityDetailsDialog identity={identity(2, "Spare")} servers={[]} onCancel={vi.fn()} />,
    );
    expect(screen.getByText("Not used by any server yet")).toBeTruthy();
    expect(screen.queryByText("Default")).toBeNull();
  });
});

describe("DeleteIdentityDialog", () => {
  const main = identity(1, "Main", true);
  const spare = identity(2, "Spare");

  it("enables Delete only after the label is typed exactly, then deletes", async () => {
    const del = vi.spyOn(api, "identityDelete").mockResolvedValue(null);
    const onDone = vi.fn();
    render(
      <DeleteIdentityDialog
        identity={main}
        identities={[main, spare]}
        servers={[server(1, "alpha", null)]}
        onBackup={vi.fn()}
        onCancel={vi.fn()}
        onDone={onDone}
      />,
    );
    expect(screen.getByText("Spare becomes the default identity.")).toBeTruthy();
    expect(
      screen.getByText(/These servers will use the default identity Spare afterwards: alpha/),
    ).toBeTruthy();
    const button = screen.getByRole<HTMLButtonElement>("button", { name: "Delete" });
    expect(button.disabled).toBe(true);
    type("Type the identity label to confirm", "Mai");
    expect(button.disabled).toBe(true);
    type("Type the identity label to confirm", "Main");
    expect(button.disabled).toBe(false);
    fireEvent.click(button);
    await waitFor(() => {
      expect(onDone).toHaveBeenCalled();
    });
    expect(del).toHaveBeenCalledWith(1);
  });

  it("offers a backup first", () => {
    const onBackup = vi.fn();
    render(
      <DeleteIdentityDialog
        identity={spare}
        identities={[main, spare]}
        servers={[]}
        onBackup={onBackup}
        onCancel={vi.fn()}
        onDone={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Back up first" }));
    expect(onBackup).toHaveBeenCalledWith(spare);
  });

  it("does not allow deleting the last identity", () => {
    render(
      <DeleteIdentityDialog
        identity={main}
        identities={[main]}
        servers={[]}
        onBackup={vi.fn()}
        onCancel={vi.fn()}
        onDone={vi.fn()}
      />,
    );
    expect(screen.getByText(/needs at least one identity/)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Delete" }).disabled).toBe(true);
  });

  it("shows a failed deletion and stays open", async () => {
    vi.spyOn(api, "identityDelete").mockRejectedValue(new Error("keyring"));
    const onDone = vi.fn();
    render(
      <DeleteIdentityDialog
        identity={spare}
        identities={[main, spare]}
        servers={[]}
        onBackup={vi.fn()}
        onCancel={vi.fn()}
        onDone={onDone}
      />,
    );
    type("Type the identity label to confirm", "Spare");
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(await screen.findByText("Something went wrong. Please try again.")).toBeTruthy();
    expect(onDone).not.toHaveBeenCalled();
  });
});
