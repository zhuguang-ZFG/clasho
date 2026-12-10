import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PiTakeoverCard } from "@/components/workbench/PiTakeoverCard";
import type { PiTakeoverStatus } from "@/lib/api/piTakeover";
import de from "@/i18n/locales/de.json";
import en from "@/i18n/locales/en.json";
import ja from "@/i18n/locales/ja.json";
import ko from "@/i18n/locales/ko.json";
import ru from "@/i18n/locales/ru.json";
import tr from "@/i18n/locales/tr.json";
import zh from "@/i18n/locales/zh.json";
import zhTW from "@/i18n/locales/zh-TW.json";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const savedStatus: PiTakeoverStatus = {
  profileId: "default",
  state: "active",
  activeGeneration: "generation-01",
  sourceDir: "/home/pi/.pi",
  sourceDigest: "a".repeat(64),
  defaultsBefore: { provider: "pi", model: "pi-model" },
  defaultsAfter: { provider: "clasho", model: "clasho-chat" },
  saved: true,
  verified: false,
  reason: null,
};

function fact(label: string) {
  return screen.getByText(label, { selector: "dt" }).nextElementSibling;
}

beforeEach(() => {
  invoke.mockReset();
});

describe("Pi profile takeover facts", () => {
  it("shows a saved profile as not verified and reads the active generation", async () => {
    invoke.mockResolvedValue(savedStatus);
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("pi_takeover_status", {
        profileId: "default",
      }),
    );
    await waitFor(() =>
      expect(fact("workbench.piTakeover.activeGeneration")).toHaveTextContent(
        "generation-01",
      ),
    );
    expect(fact("workbench.piTakeover.state")).toHaveTextContent(
      "workbench.piTakeover.stateActive",
    );
    expect(fact("workbench.piTakeover.verification")).toHaveTextContent(
      "workbench.piTakeover.notVerifiedSlice",
    );
    expect(
      screen.getByText("workbench.piTakeover.savedNotVerified"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("workbench.piTakeover.verified"),
    ).not.toBeInTheDocument();
  });

  it("keeps the route generation and profile source unknown when absent", async () => {
    invoke.mockResolvedValue({
      ...savedStatus,
      activeGeneration: null,
      sourceDir: null,
    });
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(fact("workbench.piTakeover.activeGeneration")).toHaveTextContent(
        "workbench.unknown",
      ),
    );
    expect(fact("workbench.piTakeover.profileSource")).toHaveTextContent(
      "workbench.unknown",
    );
    const accessMethod = fact("workbench.piTakeover.accessMethod");
    expect(accessMethod).toHaveTextContent("workbench.piTakeover.fixedGateway");
    expect(accessMethod).toHaveTextContent("http://127.0.0.1:43921/v1");
    expect(
      screen.getByDisplayValue("http://127.0.0.1:43921/v1"),
    ).toHaveAttribute("readonly");
  });

  it("falls back to unknown for a state label it does not map", async () => {
    invoke.mockResolvedValue({
      ...savedStatus,
      state: "future" as unknown as PiTakeoverStatus["state"],
    });
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(fact("workbench.piTakeover.state")).toHaveTextContent(
        "workbench.unknown",
      ),
    );
    expect(screen.queryByText("future")).not.toBeInTheDocument();
  });
});

const locales = { de, en, ja, ko, ru, tr, zh, "zh-TW": zhTW };
const takeoverFactKeys = [
  "accessMethod",
  "fixedGateway",
  "activeGeneration",
  "profileSource",
] as const;

describe("piTakeover locale keys", () => {
  it.each(Object.entries(locales))(
    "defines every takeover fact key in %s",
    (_locale, tree) => {
      const piTakeover = tree.workbench.piTakeover as Record<string, string>;
      for (const key of takeoverFactKeys) {
        expect(piTakeover[key]?.trim()).toBeTruthy();
      }
    },
  );
});
