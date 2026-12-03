import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMockApi,
  setApi,
  type CompanionUpdate,
  type MockApi,
  type RelayInfo,
} from "../../../api";
import { applyLanguage } from "../../../i18n";
import { axeViolations } from "../../../test/axe";
import { RelayRowsView } from "../../p2p/RelayRows";
import { CompanionNoticeView } from "./CompanionNoticeView";
import { noticeCompanions } from "./notice";
import { mumbotVersions } from "./mumbotVersions";
import { useCompanionUpdates } from "./useCompanionUpdates";

const MUMBOT_URL = "https://github.com/Mumcord/mumbot/releases/tag/v0.6.1";

function update(change: Partial<CompanionUpdate> = {}): CompanionUpdate {
  return {
    companion: "mumbot",
    state: "outdated",
    running: "0.4.1",
    latest: "0.6.1",
    security: false,
    releaseUrl: MUMBOT_URL,
    hint: false,
    notice: true,
    ...change,
  };
}

const MUMPEER = update({
  companion: "mumpeer",
  running: "0.3.0",
  latest: "0.3.2",
  releaseUrl: "https://github.com/Mumcord/mumpeer/releases/tag/v0.3.2",
});

const RELAY: RelayInfo = {
  bots: ["Jukebox"],
  host: "relay.example.org",
  status: { kind: "available" },
  firstSeen: null,
  uses: [],
  broadcastMax: null,
  registeredOnly: false,
  version: "0.3.0",
  fingerprint: null,
  previousFingerprint: null,
};

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function rows(
  companions: CompanionUpdate[],
  mumbot: { version: string | null } | null = { version: "0.4.1" },
  info: RelayInfo = RELAY,
) {
  return render(
    <dl>
      <RelayRowsView
        info={info}
        mumbot={mumbot}
        companions={companions}
        failed={false}
        onAction={vi.fn()}
        Row={Row}
      />
    </dl>,
  );
}

function valueOf(label: string): string | null | undefined {
  return screen.getByText(label).closest("div")?.querySelector("dd")?.textContent;
}

let api: MockApi;

beforeAll(async () => {
  await applyLanguage("en");
});

beforeEach(() => {
  api = createMockApi();
  setApi(api);
});

afterEach(() => {
  setApi(undefined);
});

describe("Mumbot version for everyone", () => {
  const bot = (product: string | null, version: string | null) => ({
    bot: { voice: false, modules: [] },
    product,
    version,
  });

  it("is absent without a Mumbot and ignores people and other bots", () => {
    expect(mumbotVersions([])).toBeNull();
    expect(
      mumbotVersions([bot("Jukebox", "9.9.9"), { bot: null, product: null, version: null }]),
    ).toBeNull();
  });

  it("shows one version, or the oldest and newest of several", () => {
    expect(mumbotVersions([bot("mumBOT", "0.4.1")])).toEqual({ version: "0.4.1" });
    expect(
      mumbotVersions([bot("Mumbot", "0.6.1"), bot("Mumbot", "0.10.0"), bot("Mumbot", "0.4.1")]),
    ).toEqual({ version: "0.4.1 – 0.10.0" });
    expect(mumbotVersions([bot("Mumbot", "0.6.1"), bot("Mumbot", "0.6.1")])).toEqual({
      version: "0.6.1",
    });
    expect(mumbotVersions([bot("Mumbot", null)])).toEqual({ version: null });
  });
});

describe("version rows in the server info", () => {
  it("show plain versions and nothing else without update information", () => {
    rows([]);
    expect(valueOf("Mumbot version")).toBe("0.4.1");
    expect(valueOf("Mumpeer version")).toBe("0.3.0");
    expect(screen.queryByRole("button", { name: /Release notes/ })).toBeNull();
  });

  it("have no Mumbot version row without a Mumbot", () => {
    rows([], null);
    expect(screen.queryByText("Mumbot version")).toBeNull();
  });

  it("show the update hint with a release-notes link for an admin", () => {
    const openLink = vi.spyOn(api, "openLink");
    rows([update(), MUMPEER]);
    expect(valueOf("Mumbot version")).toBe("0.4.1 · Update available: 0.6.1Release notes ↗");
    expect(valueOf("Mumpeer version")).toBe("0.3.0 · Update available: 0.3.2Release notes ↗");
    fireEvent.click(
      screen.getByRole("button", {
        name: "Release notes for Mumbot 0.6.1, opens in your browser",
      }),
    );
    expect(openLink).toHaveBeenCalledWith(MUMBOT_URL);
  });

  it("use the security wording and a warning icon", () => {
    const { container } = rows([update({ security: true })]);
    expect(valueOf("Mumbot version")).toContain("Security update available: 0.6.1");
    expect(container.querySelector('[data-icon="warning"]')).not.toBeNull();
  });

  it("say up to date without a link", () => {
    rows([update({ state: "upToDate", running: "0.6.1", releaseUrl: null, notice: false })], {
      version: "0.6.1",
    });
    expect(valueOf("Mumbot version")).toBe("0.6.1 · Up to date");
    expect(screen.queryByRole("button", { name: /Release notes/ })).toBeNull();
  });

  it("explain an unknown version", () => {
    rows(
      [
        update({ state: "unknown", running: null, hint: true, notice: false }),
        update({
          companion: "mumpeer",
          state: "unknown",
          running: null,
          latest: null,
          releaseUrl: null,
          hint: true,
          notice: false,
        }),
      ],
      { version: null },
      { ...RELAY, version: null },
    );
    expect(valueOf("Mumbot version")).toBe("Unknown · Update recommendedRelease notes ↗");
    expect(valueOf("Mumpeer version")).toBe(
      "Unknown · Needs Mumpeer 0.3.2 and Mumbot 0.6.1 or newer to be shown",
    );
  });

  it("only say Unknown for a relay whose Mumbot is already outdated", () => {
    rows(
      [
        update(),
        update({
          companion: "mumpeer",
          state: "unknown",
          running: null,
          latest: null,
          releaseUrl: null,
          hint: false,
          notice: false,
        }),
      ],
      { version: "0.4.1" },
      { ...RELAY, version: null },
    );
    expect(valueOf("Mumpeer version")).toBe("Unknown");
  });

  it("never render a version as markup", () => {
    const { container } = rows([], { version: "0.6.1<b>x" });
    expect(valueOf("Mumbot version")).toBe("0.6.1<b>x");
    expect(container.querySelector("b")).toBeNull();
  });

  it("have no accessibility violations", async () => {
    const { container } = rows([update({ security: true }), MUMPEER]);
    expect(await axeViolations(container)).toEqual([]);
  });
});

describe("the notice", () => {
  function notice(companions: CompanionUpdate[], serverName = "Raid Night", onDismiss = vi.fn()) {
    return render(
      <CompanionNoticeView
        serverName={serverName}
        companions={noticeCompanions(companions)}
        onDismiss={onDismiss}
      />,
    );
  }

  it("lists only outdated companions that were not dismissed", () => {
    const listed = noticeCompanions([
      update({ notice: false }),
      MUMPEER,
      update({ state: "upToDate", notice: false }),
      update({ state: "unknown", running: null, notice: false }),
    ]);
    expect(listed.map(({ update: one }) => one.companion)).toEqual(["mumpeer"]);
  });

  it("names the companion and the server for one outdated companion", () => {
    notice([update()]);
    expect(screen.getByRole("heading").textContent).toBe(
      'Update available for Mumbot on "Raid Night"',
    );
    expect(screen.getByText("Mumbot 0.4.1 is running. 0.6.1 is available.")).toBeTruthy();
    expect(screen.getByText("You see this because you can administer this server.")).toBeTruthy();
  });

  it("lists every outdated companion with its own link", () => {
    const openLink = vi.spyOn(api, "openLink");
    notice([update(), MUMPEER]);
    expect(screen.getByRole("heading").textContent).toBe('Updates available for "Raid Night"');
    expect(screen.getByText("Mumpeer 0.3.0 is running. 0.3.2 is available.")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", {
        name: "Release notes for Mumpeer 0.3.2, opens in your browser",
      }),
    );
    expect(openLink).toHaveBeenCalledWith(MUMPEER.releaseUrl);
  });

  it("uses the security wording and icon", () => {
    const { container } = notice([update({ security: true })]);
    expect(screen.getByRole("heading").textContent).toBe(
      'Security update available for Mumbot on "Raid Night"',
    );
    expect(
      screen.getByText("Mumbot 0.4.1 is running. 0.6.1 fixes a security problem."),
    ).toBeTruthy();
    expect(container.querySelector('[data-icon="warning"]')).not.toBeNull();

    notice([update({ security: true }), MUMPEER]);
    expect(screen.getAllByRole("heading")[1]?.textContent).toBe(
      'Security updates available for "Raid Night"',
    );
  });

  it("has one action, Dismiss, and takes no focus", () => {
    const onDismiss = vi.fn();
    notice([update()], "Raid Night", onDismiss);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(document.body);
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(onDismiss).toHaveBeenCalledOnce();
    expect(screen.queryByRole("button", { name: /close/i })).toBeNull();
  });

  it("cuts a long server name but keeps the full one for assistive technology", () => {
    const long = "A".repeat(80);
    notice([update()], long);
    const heading = screen.getByRole("heading");
    expect(heading.textContent).not.toContain(long);
    expect(heading.getAttribute("aria-label")).toBe(`Update available for Mumbot on "${long}"`);
  });

  it("shows a server name as plain text", () => {
    const { container } = notice([update()], "<img src=x>");
    expect(container.querySelector("img")).toBeNull();
  });

  it("has no accessibility violations", async () => {
    const { container } = notice([update({ security: true }), MUMPEER]);
    expect(await axeViolations(container)).toEqual([]);
  });
});

describe("update information from the backend", () => {
  function Probe({ serverIds }: { serverIds: number[] }) {
    const updates = useCompanionUpdates(serverIds);
    return <output>{JSON.stringify([...updates])}</output>;
  }
  const shown = () => JSON.parse(screen.getByRole("status").textContent) as unknown[];

  it("is empty for a server the backend tells nothing about", async () => {
    render(<Probe serverIds={[1]} />);
    await act(async () => {});
    expect(shown()).toEqual([]);
  });

  it("follows the event, per server, and disappears again", async () => {
    render(<Probe serverIds={[1, 2]} />);
    await act(async () => {});
    act(() => {
      api.mock.emit("companionUpdatesChanged", { serverId: 2, companions: [update()] });
      api.mock.emit("companionUpdatesChanged", { serverId: 3, companions: [MUMPEER] });
    });
    expect(shown()).toEqual([[2, [update()]]]);
    // Rights were lost or the companion was updated: the backend sends an empty list.
    act(() => {
      api.mock.emit("companionUpdatesChanged", { serverId: 2, companions: [] });
    });
    await waitFor(() => {
      expect(shown()).toEqual([]);
    });
  });
});
