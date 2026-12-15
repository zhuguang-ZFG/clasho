import { useLayoutEffect } from "react";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CompatibilityEntry } from "@/App";
import { readWorkbenchSnapshot } from "@/lib/api/workbench";
import { Workbench } from "@/components/workbench/Workbench";
import { WorkbenchSettings } from "@/components/workbench/WorkbenchSettings";

const native = vi.hoisted(() => ({ desktop: true, invoke: vi.fn() }));
const guard = vi.hoisted(() => ({
  dirty: false,
  pending: null as null | (() => void),
}));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => native.desktop,
  invoke: native.invoke,
}));
vi.mock("@/hooks/useTrayNavigation", () => ({ useTrayNavigation: () => {} }));
vi.mock("@/components/workbench/PiTakeoverCard", () => ({
  PiTakeoverCard: () => null,
}));
vi.mock("@/components/DeepLinkImportDialog", () => ({
  DeepLinkImportDialog: () => null,
}));
vi.mock("@/lib/query/settings", () => ({
  useSettingsQuery: () => ({
    data: { clashoOnboardingSeen: true },
    refetch: vi.fn(),
  }),
}));
vi.mock("@/lib/query/pi", () => ({
  usePiCurrentState: () => ({ refetch: vi.fn() }),
}));
vi.mock("@/lib/platform", () => ({
  isWindows: () => false,
  isLinux: () => false,
  DRAG_REGION_ATTR: {},
}));
vi.mock("@/App", () => ({
  default: function Compatibility({
    embedded,
  }: {
    embedded: {
      entry: CompatibilityEntry;
      leaveGuard: { current: null | ((proceed: () => void) => void) };
    };
  }) {
    useLayoutEffect(() => {
      embedded.leaveGuard.current = (proceed) => {
        if (guard.dirty) guard.pending = proceed;
        else proceed();
      };
      return () => {
        embedded.leaveGuard.current = null;
      };
    }, [embedded.leaveGuard]);
    return <p>Compatibility {embedded.entry.kind}</p>;
  },
}));

function openSettings() {
  render(<Workbench initialSnapshot={null} />);
  fireEvent.click(screen.getByRole("button", { name: "workbench.settings" }));
}

beforeEach(() => {
  native.desktop = true;
  native.invoke.mockReset();
  native.invoke.mockImplementation(async () => {
    return undefined;
  });
  guard.dirty = false;
  guard.pending = null;
});

describe("workbench settings directory", () => {
  it("shows supplied build capability facts without requesting runtime status", () => {
    render(
      <WorkbenchSettings
        desktop={false}
        openEditor={vi.fn()}
        onOpenOnboarding={vi.fn()}
        snapshot={{
          schemaVersion: 1,
          snapshotId: "build-snapshot",
          dataGeneration: "build-generation",
          app: {
            version: "4.0.48",
            buildId: null,
            channel: "dev",
            license: "MIT",
          },
          gateway: {
            state: "unavailable",
            reason: "not_in_build",
            explanation: "workbench.gatewayReason",
          },
          navigation: { activeSection: "agent", sections: [] },
        }}
      />,
    );
    const diagnostics = screen.getByRole("region", {
      name: "workbench.settingsGroups.diagnostics.title",
    });
    expect(
      within(diagnostics).getAllByText("workbench.unavailable"),
    ).toHaveLength(1);
    expect(
      within(diagnostics).queryByText("workbench.unknown"),
    ).not.toBeInTheDocument();
    const exportButton = within(diagnostics).getByRole("button", {
      name: "workbench.settingsGroups.diagnostics.export",
    });
    expect(exportButton).toBeDisabled();
    expect(exportButton).toHaveAccessibleDescription(
      "workbench.desktopRequired",
    );
    fireEvent.click(exportButton);
    expect(native.invoke).not.toHaveBeenCalled();
    const about = screen.getByRole("region", {
      name: "workbench.settingsGroups.about.title",
    });
    expect(within(about).getByText("4.0.48")).toBeVisible();
    expect(within(about).getByText("dev")).toBeVisible();
    expect(within(about).getByText("MIT")).toBeVisible();
    expect(
      within(about).getByText("workbench.settingsGroups.about.notSupplied"),
    ).toBeVisible();
    expect(
      within(about).queryByText("workbench.unknown"),
    ).not.toBeInTheDocument();
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("exports diagnostics only after an explicit click and reports every outcome", async () => {
    const base = native.invoke.getMockImplementation();
    let outcome: boolean | "reject" = true;
    native.invoke.mockImplementation(async (command: string, args: unknown) => {
      if (command === "export_workbench_diagnostics") {
        if (outcome === "reject") throw new Error("write failed");
        return outcome;
      }
      return base?.(command, args);
    });
    openSettings();
    const diagnostics = screen.getByRole("region", {
      name: "workbench.settingsGroups.diagnostics.title",
    });
    const button = within(diagnostics).getByRole("button", {
      name: "workbench.settingsGroups.diagnostics.export",
    });
    expect(button).toBeEnabled();
    expect(native.invoke).not.toHaveBeenCalledWith(
      "export_workbench_diagnostics",
    );

    act(() => {
      button.click();
      button.click();
    });
    expect(await within(diagnostics).findByRole("status")).toHaveTextContent(
      "workbench.settingsGroups.diagnostics.exported",
    );
    expect(
      native.invoke.mock.calls.filter(
        ([command]) => command === "export_workbench_diagnostics",
      ),
    ).toHaveLength(1);

    outcome = false;
    fireEvent.click(button);
    await waitFor(() =>
      expect(within(diagnostics).getByRole("status")).toHaveTextContent(
        "workbench.settingsGroups.diagnostics.cancelled",
      ),
    );

    outcome = "reject";
    fireEvent.click(button);
    expect(await within(diagnostics).findByRole("alert")).toHaveTextContent(
      "workbench.settingsGroups.diagnostics.failed",
    );
  });

  it("exposes seven settings groups and omits the removed channels area", () => {
    openSettings();
    expect(
      screen
        .getAllByRole("heading", { level: 2 })
        .map((heading) => heading.textContent?.trim()),
    ).toEqual([
      "workbench.settingsGroups.general.title",
      "workbench.tools",
      "workbench.settingsGroups.external.title",
      "workbench.settingsGroups.migration.title",
      "workbench.settingsGroups.updates.title",
      "workbench.settingsGroups.diagnostics.title",
      "workbench.settingsGroups.about.title",
    ]);
    expect(
      screen
        .getByRole("navigation")
        .querySelectorAll("[data-workbench-section]"),
    ).toHaveLength(3);
    expect(
      screen.queryByRole("button", { name: "workbench.channels" }),
    ).not.toBeInTheDocument();
    const external = screen.getByRole("region", {
      name: "workbench.settingsGroups.external.title",
    });
    expect(
      within(external).getByText("workbench.chipdeck.intro"),
    ).toBeVisible();
    expect(
      within(external).getByText("workbench.chipdeck.notReady"),
    ).toBeVisible();
    for (const group of ["updates"]) {
      const region = screen.getByRole("region", {
        name: `workbench.settingsGroups.${group}.title`,
      });
      expect(
        within(region).getByText(`workbench.settingsGroups.${group}.reason`),
      ).toBeVisible();
      expect(within(region).queryByRole("button")).not.toBeInTheDocument();
      expect(within(region).queryByRole("link")).not.toBeInTheDocument();
    }
    for (const action of ["read", "preview", "apply", "rollback"]) {
      expect(
        within(external).getByRole("button", {
          name: `workbench.chipdeck.${action}`,
        }),
      ).toBeDisabled();
    }
    const migration = screen.getByRole("region", {
      name: "workbench.settingsGroups.migration.title",
    });
    expect(
      within(migration).getByText("workbench.settingsGroups.migration.reason"),
    ).toBeVisible();
    expect(
      within(migration).queryByText("workbench.unavailable"),
    ).not.toBeInTheDocument();
    expect(
      within(migration).getByRole("button", {
        name: "workbench.onboarding.open",
      }),
    ).toBeVisible();
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("opens actual compatibility owners and preserves their dirty leave guard", async () => {
    openSettings();
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.preferences" }),
    );
    expect(await screen.findByText("Compatibility preferences")).toBeVisible();
    guard.dirty = true;
    fireEvent.click(screen.getByRole("button", { name: "common.back" }));
    expect(screen.getByText("Compatibility preferences")).toBeVisible();
    expect(guard.pending).not.toBeNull();
    guard.dirty = false;
    act(() => guard.pending?.());
    await waitFor(() =>
      expect(
        screen.queryByText("Compatibility preferences"),
      ).not.toBeInTheDocument(),
    );
    fireEvent.click(screen.getByRole("button", { name: "workbench.tools" }));
    expect(await screen.findByText("Compatibility tools")).toBeVisible();
  });

  it("returns to the previous workbench area and keeps only three primary pages", () => {
    render(<Workbench initialSnapshot={null} />);
    fireEvent.click(screen.getByRole("button", { name: "workbench.settings" }));
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.backToWorkbench" }),
    );
    expect(
      screen.getByRole("button", { name: "workbench.agent" }),
    ).toHaveAttribute("aria-current", "page");
    expect(
      screen
        .getByRole("navigation")
        .querySelectorAll("[data-workbench-section]"),
    ).toHaveLength(3);
  });

  it("keeps desktop-only editors inert in browser preview and shows honest unknown diagnostic facts", () => {
    native.desktop = false;
    openSettings();
    for (const name of ["workbench.preferences", "workbench.tools"]) {
      const button = screen.getByRole("button", { name });
      expect(button).toHaveAttribute("aria-disabled", "true");
      expect(button).toHaveAccessibleDescription("workbench.desktopRequired");
      fireEvent.click(button);
    }
    expect(screen.queryByText(/Compatibility /)).not.toBeInTheDocument();
    expect(native.invoke).not.toHaveBeenCalled();
    const diagnostics = screen.getByRole("region", {
      name: "workbench.settingsGroups.diagnostics.title",
    });
    expect(within(diagnostics).getAllByText("workbench.unknown")).toHaveLength(
      1,
    );
    expect(
      within(diagnostics).getByRole("button", {
        name: "workbench.settingsGroups.diagnostics.export",
      }),
    ).toBeDisabled();
  });
});

const buildFacts = {
  version: "4.0.48",
  buildId: null,
  channel: "dev",
  license: "MIT",
};

function snapshot(overrides: Record<string, unknown> = {}) {
  return {
    schemaVersion: 1,
    snapshotId: "snapshot-1",
    dataGeneration: "generation-1",
    app: buildFacts,
    gateway: {
      state: "unavailable",
      reason: "not_in_build",
      explanation: "workbench.gatewayReason",
    },
    navigation: {
      activeSection: "agent",
      sections: [
        {
          id: "agent",
          label: "workbench.agent",
          availability: "available",
          reason: null,
        },
        {
          id: "documents",
          label: "workbench.documents",
          availability: "unavailable",
          reason: "workbench.documentsReason",
        },
        {
          id: "settings",
          label: "workbench.settings",
          availability: "available",
          reason: null,
        },
      ],
    },
    ...overrides,
  };
}

describe("workbench snapshot build facts", () => {
  it("accepts an unobserved session gateway without inferring readiness", async () => {
    const gateway = {
      state: "unknown",
      reason: "not_observed",
      explanation: "workbench.gatewayUnobserved",
    };
    native.invoke.mockResolvedValue(snapshot({ gateway }));
    await expect(readWorkbenchSnapshot()).resolves.toMatchObject({ gateway });
    for (const change of [{ state: "ready" }, { reason: "not_in_build" }]) {
      native.invoke.mockResolvedValue(
        snapshot({ gateway: { ...gateway, ...change } }),
      );
      await expect(readWorkbenchSnapshot()).rejects.toThrow(
        "workbench_snapshot_unsupported",
      );
    }
  });

  it("accepts and returns the native build identity", async () => {
    native.invoke.mockResolvedValue(snapshot());

    await expect(readWorkbenchSnapshot()).resolves.toMatchObject({
      app: buildFacts,
    });
  });

  it("accepts the shipped bundled-reader shape", async () => {
    const bundled = snapshot({
      geometryEpoch: 3,
      commands: { "reader.mount": { state: "available" } },
    });
    bundled.navigation.sections[1] = {
      id: "documents",
      label: "workbench.documents",
      availability: "available",
      reason: null,
    };
    native.invoke.mockResolvedValue(bundled);

    await expect(readWorkbenchSnapshot()).resolves.toMatchObject({
      geometryEpoch: 3,
    });
  });

  it("rejects an available reader mount without a geometry epoch", async () => {
    const inconsistent = snapshot({
      commands: { "reader.mount": { state: "available" } },
    });
    inconsistent.navigation.sections[1] = {
      id: "documents",
      label: "workbench.documents",
      availability: "available",
      reason: null,
    };
    native.invoke.mockResolvedValue(inconsistent);

    await expect(readWorkbenchSnapshot()).rejects.toThrow(
      "workbench_snapshot_unsupported",
    );
  });

  it.each([
    ["missing app", undefined],
    ["empty version", { ...buildFacts, version: " " }],
    ["non-string build id", { ...buildFacts, buildId: 7 }],
    ["unknown channel", { ...buildFacts, channel: "beta" }],
    ["empty license", { ...buildFacts, license: "" }],
  ])("rejects a snapshot with %s", async (_name, build) => {
    native.invoke.mockResolvedValue(snapshot({ app: build }));

    await expect(readWorkbenchSnapshot()).rejects.toThrow(
      "workbench_snapshot_unsupported",
    );
  });
});
