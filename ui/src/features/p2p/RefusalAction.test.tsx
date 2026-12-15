import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { applyLanguage } from "../../i18n";
import { RefusalAction } from "./RefusalAction";

const openRegisterDialog = vi.hoisted(() => vi.fn());
vi.mock("../userpanel/registerPrompt", () => ({ openRegisterDialog }));
const reconnectKeepingChannel = vi.hoisted(() => vi.fn());
vi.mock("./reconnect", () => ({ reconnectKeepingChannel }));

beforeEach(async () => {
  vi.clearAllMocks();
  await applyLanguage("en");
});

describe("RefusalAction", () => {
  it("opens the register dialog for a guest", () => {
    render(<RefusalAction hint="register" serverId={3} />);
    fireEvent.click(screen.getByRole("button", { name: "How to register" }));
    expect(openRegisterDialog).toHaveBeenCalledOnce();
    expect(reconnectKeepingChannel).not.toHaveBeenCalled();
  });

  it("reconnects the server for an unknown client", () => {
    reconnectKeepingChannel.mockResolvedValue(undefined);
    render(<RefusalAction hint="reconnect" serverId={3} />);
    fireEvent.click(screen.getByRole("button", { name: "Reconnect" }));
    expect(reconnectKeepingChannel).toHaveBeenCalledWith(3);
    expect(openRegisterDialog).not.toHaveBeenCalled();
  });

  it("logs a failed reconnect instead of throwing", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    reconnectKeepingChannel.mockRejectedValue(new Error("down"));
    render(<RefusalAction hint="reconnect" serverId={3} />);
    fireEvent.click(screen.getByRole("button", { name: "Reconnect" }));
    await vi.waitFor(() => {
      expect(error).toHaveBeenCalled();
    });
  });
});
