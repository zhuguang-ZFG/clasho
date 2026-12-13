import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Workbench } from "@/components/workbench/Workbench";
import { piApi, type PiCurrentState } from "@/lib/api/pi";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));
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
vi.mock("@/lib/platform", () => ({
  isWindows: () => false,
  isLinux: () => false,
  DRAG_REGION_ATTR: {},
}));
vi.mock("@/lib/api/pi", () => ({
  piApi: { getCurrentState: vi.fn() },
}));

const read = vi.mocked(piApi.getCurrentState);
const state = (provider: string, model: string) => ({
  enabledProviderIds: [provider],
  defaultProviderId: provider,
  defaultModelId: model,
});

function renderWorkbench(cached?: PiCurrentState) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  if (cached) client.setQueryData(["pi", "currentState"], cached);
  render(
    <QueryClientProvider client={client}>
      <Workbench initialSnapshot={null} />
    </QueryClientProvider>,
  );
  return client;
}

function fact(label: string) {
  return screen.getByText(label, { selector: "dt" }).nextElementSibling;
}

function select(client: "Pi" | "Oh My Pi (OMP)") {
  fireEvent.click(
    screen.getByRole("button", {
      name: new RegExp(`^${client.replace(/[()]/g, "\\$&")} `),
    }),
  );
}

beforeEach(() => {
  read.mockReset();
});

describe("workbench explicit client configuration readback", () => {
  it("keeps cached values hidden until explicitly reading and isolates Pi from OMP", async () => {
    read.mockImplementation(async (app) =>
      app === "omp"
        ? state("omp-provider", "organization/omp-model")
        : state("pi-provider", "organization/pi-model"),
    );
    renderWorkbench(state("cached-provider", "cached-model"));
    select("Pi");
    expect(read).not.toHaveBeenCalled();
    expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
    expect(screen.queryByText("cached-model")).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.agentRead" }),
    );
    await waitFor(() =>
      expect(fact("usage.model")).toHaveTextContent("organization/pi-model"),
    );
    expect(fact("workbench.provider")).toHaveTextContent("pi-provider");
    expect(fact("workbench.verification")).toHaveTextContent(
      "workbench.unknown",
    );

    select("Oh My Pi (OMP)");
    expect(read).toHaveBeenCalledTimes(1);
    expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
    expect(screen.queryByText("organization/pi-model")).not.toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.agentRead" }),
    );
    await waitFor(() =>
      expect(fact("usage.model")).toHaveTextContent("organization/omp-model"),
    );
    expect(fact("workbench.provider")).toHaveTextContent("omp-provider");

    select("Pi");
    expect(fact("usage.model")).toHaveTextContent("organization/pi-model");
    expect(read.mock.calls.map(([app]) => app)).toEqual(["pi", "omp"]);
    expect(fact("workbench.verification")).toHaveTextContent(
      "workbench.unknown",
    );
  });

  it("hides stale values while reading and after a failed reread", async () => {
    read.mockResolvedValueOnce(state("pi-provider", "old-model"));
    renderWorkbench();
    select("Pi");
    const button = screen.getByRole("button", { name: "workbench.agentRead" });
    fireEvent.click(button);
    await waitFor(() =>
      expect(fact("usage.model")).toHaveTextContent("old-model"),
    );

    let rejectRead!: (reason: Error) => void;
    read.mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          rejectRead = reject;
        }),
    );
    fireEvent.click(button);
    await waitFor(() =>
      expect(fact("usage.model")).toHaveTextContent("common.loading"),
    );
    expect(screen.queryByText("old-model")).not.toBeInTheDocument();
    rejectRead(new Error("unreadable"));
    expect(
      await screen.findByText("workbench.agentReadError"),
    ).toBeInTheDocument();
    expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
    expect(fact("workbench.provider")).toHaveTextContent("workbench.unknown");
    expect(fact("workbench.verification")).toHaveTextContent(
      "workbench.unknown",
    );
  });

  it("does not show a late Pi response in the selected OMP detail", async () => {
    let resolvePi!: (value: PiCurrentState) => void;
    read.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolvePi = resolve;
        }),
    );
    const client = renderWorkbench();
    select("Pi");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.agentRead" }),
    );
    await waitFor(() => expect(read).toHaveBeenCalledWith("pi"));
    select("Oh My Pi (OMP)");
    resolvePi(state("pi-only-provider", "pi-only-model"));
    await waitFor(() =>
      expect(client.getQueryData(["pi", "currentState"])).toEqual(
        state("pi-only-provider", "pi-only-model"),
      ),
    );
    expect(read).toHaveBeenCalledTimes(1);
    expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
    expect(fact("workbench.provider")).toHaveTextContent("workbench.unknown");
    expect(screen.queryByText("pi-only-model")).not.toBeInTheDocument();
    expect(fact("workbench.verification")).toHaveTextContent(
      "workbench.unknown",
    );
  });

  it.each(["", " \t\n "])(
    "shows unconfirmed for a blank model %j while keeping the provider",
    async (model) => {
      read.mockResolvedValueOnce(state("native-provider", model));
      renderWorkbench();
      select("Pi");
      fireEvent.click(
        screen.getByRole("button", { name: "workbench.agentRead" }),
      );
      await waitFor(() =>
        expect(fact("workbench.provider")).toHaveTextContent("native-provider"),
      );
      expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
      expect(fact("workbench.verification")).toHaveTextContent(
        "workbench.unknown",
      );
    },
  );

  it("shows unconfirmed for a missing model without guessing from provider membership", async () => {
    read.mockResolvedValueOnce({
      enabledProviderIds: ["native-provider"],
      defaultProviderId: "native-provider",
      defaultModelId: null,
    });
    renderWorkbench();
    select("Pi");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.agentRead" }),
    );
    await waitFor(() =>
      expect(fact("workbench.provider")).toHaveTextContent("native-provider"),
    );
    expect(fact("usage.model")).toHaveTextContent("workbench.unknown");
    expect(fact("workbench.verification")).toHaveTextContent(
      "workbench.unknown",
    );
  });
});
