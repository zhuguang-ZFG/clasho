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
  native.invoke.mockImplementation(async (command: string) => {
    if (command === "external_newapi_status") {
      return { configured: false, baseUrl: null };
    }
    if (command === "managed_newapi_status") {
      return {
        state: "unavailable",
        reason: "managed_backend_not_packaged",
        version: null,
        executableSha256: null,
        instanceId: null,
        port: null,
        lastVerifiedUnix: null,
      };
    }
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
        onNavigateToAgent={vi.fn()}
        onOpenOnboarding={vi.fn()}
        snapshot={{
          schemaVersion: 1,
          snapshotId: "build-snapshot",
          dataGeneration: "build-generation",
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
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("exposes the eight groups while limiting backend reads to resource inventory and Pi status", () => {
    openSettings();
    expect(
      screen
        .getAllByRole("heading", { level: 2 })
        .map((heading) => heading.textContent?.trim()),
    ).toEqual([
      "workbench.settingsGroups.general.title",
      "workbench.tools",
      "workbench.settingsGroups.backends.title",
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
    ).toHaveLength(4);
    for (const group of ["external", "updates"]) {
      const region = screen.getByRole("region", {
        name: `workbench.settingsGroups.${group}.title`,
      });
      expect(
        within(region).getByText(`workbench.settingsGroups.${group}.reason`),
      ).toBeVisible();
      expect(within(region).queryByRole("button")).not.toBeInTheDocument();
      expect(within(region).queryByRole("link")).not.toBeInTheDocument();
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
    const backends = screen.getByRole("region", {
      name: "workbench.settingsGroups.backends.title",
    });
    expect(
      within(backends).getByRole("button", { name: "workbench.agent" }),
    ).toBeVisible();
    expect(
      within(backends).getByRole("button", {
        name: /workbench.managedBackendStart/,
      }),
    ).toBeDisabled();
    expect(native.invoke).toHaveBeenCalledTimes(4);
    expect(native.invoke).toHaveBeenCalledWith("managed_newapi_status");
    expect(native.invoke).toHaveBeenCalledWith("external_newapi_status");
    expect(native.invoke).toHaveBeenCalledWith("pi_takeover_status", {
      profileId: "default",
    });
  });

  it("shows explicit external NewAPI controls while keeping managed start disabled without a bundle", async () => {
    openSettings();

    const backends = screen.getByRole("region", {
      name: "workbench.settingsGroups.backends.title",
    });
    expect(
      await within(backends).findByText("workbench.externalNewApiNotConnected"),
    ).toBeInTheDocument();
    expect(
      within(backends).getByRole("button", {
        name: "workbench.externalNewApiConnect",
      }),
    ).toBeDisabled();
    await waitFor(() =>
      expect(
        within(backends).getByRole("button", {
          name: /workbench.managedBackendStart/,
        }),
      ).toBeDisabled(),
    );
    expect(
      within(backends).getByLabelText("workbench.externalNewApiUrl"),
    ).toBeInTheDocument();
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

  it("returns to the previous workbench area rather than opening a new primary page", () => {
    render(<Workbench initialSnapshot={null} />);
    fireEvent.click(screen.getByRole("button", { name: "workbench.channels" }));
    fireEvent.click(screen.getByRole("button", { name: "workbench.settings" }));
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.backToWorkbench" }),
    );
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
      "workbench.channels",
    );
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
  });
});
