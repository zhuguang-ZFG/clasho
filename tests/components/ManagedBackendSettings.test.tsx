import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ManagedBackendSettings } from "@/components/workbench/ManagedBackendSettings";

describe("managed NewAPI settings", () => {
  it("explains managed and external backend availability without credential controls", () => {
    render(<ManagedBackendSettings onNavigateToAgent={vi.fn()} />);

    expect(
      screen.getByRole("heading", {
        name: "workbench.settingsGroups.backends.title",
        level: 2,
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.managedBackendSupervisorMissing"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.settingsGroups.backends.reason"),
    ).toBeInTheDocument();
    expect(screen.getAllByText("workbench.unavailable")).toHaveLength(2);
    expect(
      screen.queryByLabelText(/url|address|endpoint/i),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText(/password|token|api.?key|credential/i),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /connect|start|enable/i }),
    ).not.toBeInTheDocument();
  });

  it("provides a navigation-only link to the Agent resource status", () => {
    const onNavigateToAgent = vi.fn();
    render(<ManagedBackendSettings onNavigateToAgent={onNavigateToAgent} />);

    fireEvent.click(screen.getByRole("button", { name: "workbench.agent" }));

    expect(onNavigateToAgent).toHaveBeenCalledTimes(1);
  });
});
