import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { OnboardingDialog } from "@/components/workbench/OnboardingDialog";

// The dialog owns only display state and the preview command; persistence of
// the completion flag belongs to its Workbench host.

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key}:${Object.values(options).join(",")}` : key,
  }),
}));

const preview = {
  sourceName: "backup.sql",
  tables: [
    { name: "providers", rows: 2 },
    { name: "settings", rows: 1 },
  ],
  totalRows: 3,
};

beforeEach(() => {
  invoke.mockReset();
});

function renderDialog(onDone = vi.fn().mockResolvedValue(undefined)) {
  render(<OnboardingDialog open onDone={onDone} />);
  return onDone;
}

describe("first-run setup", () => {
  it("shows three starts and leaves unavailable actions disabled with a reason", () => {
    renderDialog();

    expect(
      screen.getByRole("dialog", { name: "workbench.onboarding.title" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", {
        name: "workbench.onboarding.newUnavailable",
      }),
    ).toBeDisabled();
    expect(
      screen.getByRole("button", {
        name: "workbench.onboarding.applyUnavailable",
      }),
    ).toBeDisabled();
    expect(
      screen.getByText("workbench.onboarding.newReason"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.onboarding.applyReason"),
    ).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("routes existing NewAPI users to backend settings after recording setup", async () => {
    const onDone = renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.existingAction",
      }),
    );

    await waitFor(() => expect(onDone).toHaveBeenCalledWith("backends"));
  });

  it("previews exported SQL counts without offering an import action", async () => {
    invoke.mockResolvedValue(preview);
    const onDone = renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );

    expect(
      await screen.findByText(/workbench\.onboarding\.previewSummary:/),
    ).toHaveTextContent("backup.sql");
    expect(
      screen.getAllByText(/workbench\.onboarding\.previewRow:/),
    ).toHaveLength(2);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("legacy_import_preview");
    expect(
      screen.getByRole("button", {
        name: "workbench.onboarding.applyUnavailable",
      }),
    ).toBeDisabled();
    expect(onDone).not.toHaveBeenCalled();
  });

  it("clears the previous preview when a later preview fails", async () => {
    invoke
      .mockResolvedValueOnce(preview)
      .mockRejectedValueOnce("legacy_import_unreadable");
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    expect(
      await screen.findByText(/workbench\.onboarding\.previewSummary:/),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.previewUnreadable",
    );
    expect(
      screen.queryByText(/workbench\.onboarding\.previewSummary:/),
    ).not.toBeInTheDocument();
  });

  it("clears a previous preview error when setup is reopened", async () => {
    invoke.mockRejectedValue("legacy_import_unreadable");
    const onDone = vi.fn().mockResolvedValue(undefined);
    const { rerender } = render(<OnboardingDialog open onDone={onDone} />);

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.previewUnreadable",
    );

    rerender(<OnboardingDialog open={false} onDone={onDone} />);
    rerender(<OnboardingDialog open onDone={onDone} />);
    await waitFor(() =>
      expect(screen.queryByRole("alert")).not.toBeInTheDocument(),
    );
  });

  it("resets preview state when setup is reopened", async () => {
    invoke.mockResolvedValue(preview);
    const onDone = vi.fn().mockResolvedValue(undefined);
    const { rerender } = render(<OnboardingDialog open onDone={onDone} />);

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    expect(
      await screen.findByText(/workbench\.onboarding\.previewSummary:/),
    ).toBeInTheDocument();

    rerender(<OnboardingDialog open={false} onDone={onDone} />);
    rerender(<OnboardingDialog open onDone={onDone} />);
    await waitFor(() =>
      expect(
        screen.queryByText(/workbench\.onboarding\.previewSummary:/),
      ).not.toBeInTheDocument(),
    );
  });

  it("clears stale counts when the file picker is cancelled", async () => {
    invoke.mockResolvedValueOnce(preview).mockResolvedValueOnce(null);
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    expect(
      await screen.findByText(/workbench\.onboarding\.previewSummary:/),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );
    await waitFor(() =>
      expect(
        screen.queryByText(/workbench\.onboarding\.previewSummary:/),
      ).not.toBeInTheDocument(),
    );
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows the timeout message instead of calling the file unreadable", async () => {
    invoke.mockRejectedValue("legacy_import_timeout");
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.previewTimeout",
    );
  });

  it("maps a too-large backup to its specific message", async () => {
    invoke.mockRejectedValue("legacy_import_too_large");
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.previewTooLarge",
    );
  });

  it("rejects malformed preview payloads instead of rendering guessed counts", async () => {
    invoke.mockResolvedValue({
      sourceName: "backup.sql",
      tables: [{ name: "providers", rows: 2 }],
      totalRows: 3,
    });
    renderDialog();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.onboarding.previewAction",
      }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.previewFailed",
    );
    expect(
      screen.queryByText(/workbench\.onboarding\.previewSummary:/),
    ).not.toBeInTheDocument();
  });

  it("keeps the setup visible when saving progress fails", async () => {
    const onDone = vi.fn().mockRejectedValue(new Error("disk full"));
    renderDialog(onDone);

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.onboarding.skip" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.onboarding.saveFailed",
    );
    expect(
      screen.getByRole("dialog", { name: "workbench.onboarding.title" }),
    ).toBeInTheDocument();
  });
});
