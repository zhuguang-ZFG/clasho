import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { WelfareCheckinPane } from "@/components/workbench/WelfareCheckinPane";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { defaultValue?: string }) =>
      options?.defaultValue ?? key,
  }),
}));

const previewId = "11111111-1111-4111-8111-111111111111";
const siteId = "22222222-2222-4222-8222-222222222222";

function site(overrides: Record<string, unknown> = {}) {
  return {
    id: siteId,
    title: "One",
    origin: "https://one.example",
    connectorAvailable: false,
    state: "unsupported",
    enabled: false,
    localTime: "09:00",
    timezone: "UTC",
    nextRun: null,
    lastRun: null,
    reason: null,
    ...overrides,
  };
}

function preview() {
  return {
    previewId,
    candidates: [
      { title: "One", origin: "https://one.example", folderPath: ["AI"] },
    ],
    rejected: [{ title: "Local", reason: "local_or_private_address" }],
    duplicateCount: 2,
  };
}

beforeEach(() => {
  native.invoke.mockReset();
});

describe("welfare check-in settings pane", () => {
  it("stays inert on non-desktop surfaces", () => {
    render(<WelfareCheckinPane desktop={false} />);

    expect(
      screen.getByRole("heading", {
        name: "workbench.settingsGroups.welfare.title",
        level: 2,
      }),
    ).toBeInTheDocument();
    expect(screen.getByText("workbench.unavailable")).toBeInTheDocument();
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("previews bookmarks without saving until the user confirms", async () => {
    native.invoke.mockImplementation((command: string) => {
      if (command === "welfare_checkin_list_sites") return Promise.resolve([]);
      if (command === "welfare_checkin_preview_bookmarks") {
        return Promise.resolve(preview());
      }
      return Promise.reject(new Error(`unexpected ${command}`));
    });
    const user = userEvent.setup();
    render(<WelfareCheckinPane desktop />);

    await user.click(
      screen.getByRole("button", { name: "workbench.welfare.import" }),
    );

    expect(
      await screen.findByRole("checkbox", {
        name: "workbench.welfare.candidate One",
      }),
    ).toBeChecked();
    expect(
      screen.getByText(
        /workbench\.welfare\.rejections\.local_or_private_address/,
      ),
    ).toBeInTheDocument();
    expect(native.invoke).not.toHaveBeenCalledWith(
      "welfare_checkin_confirm_candidates",
      expect.anything(),
    );
  });

  it("confirms only the selected candidates", async () => {
    native.invoke.mockImplementation((command: string) => {
      if (command === "welfare_checkin_list_sites") return Promise.resolve([]);
      if (command === "welfare_checkin_preview_bookmarks") {
        return Promise.resolve({
          ...preview(),
          candidates: [
            ...preview().candidates,
            { title: "Two", origin: "https://two.example", folderPath: [] },
          ],
        });
      }
      if (command === "welfare_checkin_confirm_candidates") {
        return Promise.resolve([site()]);
      }
      return Promise.reject(new Error(`unexpected ${command}`));
    });
    const user = userEvent.setup();
    render(<WelfareCheckinPane desktop />);

    await user.click(
      screen.getByRole("button", { name: "workbench.welfare.import" }),
    );
    await user.click(
      await screen.findByRole("checkbox", {
        name: "workbench.welfare.candidate One",
      }),
    );
    await user.click(
      screen.getByRole("button", { name: "workbench.welfare.confirm" }),
    );

    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith(
        "welfare_checkin_confirm_candidates",
        { previewId, selectedIndices: [1] },
      ),
    );
  });

  it("cannot enable a site without a connector", async () => {
    native.invoke.mockResolvedValue([site()]);
    render(<WelfareCheckinPane desktop />);

    expect(
      await screen.findByRole("button", { name: "workbench.welfare.enable" }),
    ).toBeDisabled();
    expect(
      screen.getByText("workbench.welfare.noConnector"),
    ).toBeInTheDocument();
  });

  it("removes a site and refreshes the list", async () => {
    native.invoke.mockImplementation((command: string) => {
      if (command === "welfare_checkin_list_sites")
        return Promise.resolve([site()]);
      if (command === "welfare_checkin_remove_site") {
        return Promise.resolve("removed");
      }
      return Promise.reject(new Error(`unexpected ${command}`));
    });
    const user = userEvent.setup();
    render(<WelfareCheckinPane desktop />);

    await user.click(
      await screen.findByRole("button", { name: "workbench.welfare.remove" }),
    );

    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith(
        "welfare_checkin_remove_site",
        { id: siteId },
      ),
    );
    await waitFor(() =>
      expect(
        native.invoke.mock.calls.filter(
          ([command]) => command === "welfare_checkin_list_sites",
        ),
      ).toHaveLength(2),
    );
  });

  it("rejects a response carrying fields outside the DTO", async () => {
    native.invoke.mockResolvedValue([site({ secret: "leak" })]);
    render(<WelfareCheckinPane desktop />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "invalid_response",
    );
  });
});
