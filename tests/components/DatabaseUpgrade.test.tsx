import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DatabaseUpgrade } from "@/components/DatabaseUpgrade";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(() => {
  invoke.mockReset();
});

function renderRecovery() {
  render(<DatabaseUpgrade payload={{ db_version: 9, supported_version: 8 }} />);
}

describe("Clasho database recovery", () => {
  it("keeps folder access without offering an unrelated update", async () => {
    invoke.mockResolvedValue({ status: "unconfigured" });
    renderRecovery();

    expect(await screen.findByText("dbUpgrade.noUpdateChannel")).toBeVisible();
    expect(
      screen.queryByRole("button", { name: "升级应用" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "打开发布页" }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "打开配置目录" }));
    expect(invoke).toHaveBeenCalledWith("open_app_config_folder");
  });

  it("retries a failed check without attempting to install", async () => {
    invoke.mockRejectedValueOnce(new Error("offline"));
    invoke.mockResolvedValueOnce({ status: "available", version: "4.1.0" });
    renderRecovery();

    fireEvent.click(
      await screen.findByRole("button", { name: "settings.checkForUpdates" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "升级应用" })).toBeEnabled(),
    );
    expect(invoke.mock.calls).toEqual([
      ["check_app_update_available"],
      ["check_app_update_available"],
    ]);
  });
});
