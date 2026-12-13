import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Workbench } from "@/components/workbench/Workbench";

// Exercises the first-run gate around the real Workbench shell with only the
// native status cards replaced by inert stubs.

const mocks = vi.hoisted(() => ({
  settings: { clashoOnboardingSeen: false } as {
    clashoOnboardingSeen?: boolean;
  },
  invoke: vi.fn(),
  refetch: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: mocks.invoke,
}));
vi.mock("@/hooks/useTrayNavigation", () => ({ useTrayNavigation: () => {} }));
vi.mock("@/components/DeepLinkImportDialog", () => ({
  DeepLinkImportDialog: () => null,
}));
vi.mock("@/components/workbench/ManagedBackendCard", () => ({
  ManagedBackendCard: () => null,
}));
vi.mock("@/components/workbench/PiTakeoverCard", () => ({
  PiTakeoverCard: () => null,
}));
vi.mock("@/lib/platform", () => ({
  isWindows: () => false,
  isLinux: () => false,
  DRAG_REGION_ATTR: {},
  DRAG_REGION_ENABLED: false,
}));
vi.mock("@/lib/query/settings", () => ({
  useSettingsQuery: () => ({
    data: mocks.settings,
    refetch: mocks.refetch,
  }),
}));
vi.mock("@/lib/query/pi", () => ({
  usePiCurrentState: () => ({
    isFetching: false,
    isError: false,
    isSuccess: false,
    refetch: vi.fn(),
  }),
}));

beforeEach(() => {
  mocks.settings = { clashoOnboardingSeen: false };
  mocks.invoke.mockReset().mockResolvedValue(undefined);
  mocks.refetch.mockReset().mockResolvedValue(undefined);
});

describe("workbench first-run gate", () => {
  it("does not open setup when the settings flag is already true", () => {
    mocks.settings = { clashoOnboardingSeen: true };
    render(<Workbench initialSnapshot={null} />);

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(mocks.invoke).not.toHaveBeenCalledWith(
      "mark_clasho_onboarding_seen",
    );
  });

  it("opens setup before the workbench and records a skip", async () => {
    render(<Workbench initialSnapshot={null} />);

    expect(
      await screen.findByRole("dialog", {
        name: "workbench.onboarding.title",
      }),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.onboarding.skip" }),
    );

    await waitFor(() =>
      expect(mocks.invoke).toHaveBeenCalledWith("mark_clasho_onboarding_seen"),
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(mocks.refetch).toHaveBeenCalled();
  });

  it("reopens setup from the settings migration group after dismissal", async () => {
    render(<Workbench initialSnapshot={null} />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "workbench.onboarding.skip",
      }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );

    fireEvent.click(screen.getByRole("button", { name: "workbench.settings" }));
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.onboarding.open" }),
    );

    expect(
      screen.getByRole("dialog", { name: "workbench.onboarding.title" }),
    ).toBeInTheDocument();
  });

  it("continues to backend settings for existing NewAPI users", async () => {
    render(<Workbench initialSnapshot={null} />);

    fireEvent.click(
      await screen.findByRole("button", {
        name: "workbench.onboarding.existingAction",
      }),
    );

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "workbench.settings",
      }),
    ).toBeInTheDocument();
    expect(mocks.invoke).toHaveBeenCalledWith("mark_clasho_onboarding_seen");
  });

  it("keeps setup open when the flag cannot be written", async () => {
    mocks.invoke.mockRejectedValue("permission denied");
    render(<Workbench initialSnapshot={null} />);

    fireEvent.click(
      await screen.findByRole("button", {
        name: "workbench.onboarding.skip",
      }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.saveFailed",
    );
    expect(
      screen.getByRole("dialog", { name: "workbench.onboarding.title" }),
    ).toBeInTheDocument();
  });
});
