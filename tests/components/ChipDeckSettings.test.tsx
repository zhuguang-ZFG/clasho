import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ChipDeckSettings } from "@/components/workbench/ChipDeckSettings";
import type { ChipDeckCandidateReport } from "@/lib/api/chipdeck";

const native = vi.hoisted(() => ({ check: vi.fn(), open: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: native.open }));
vi.mock("@/lib/api/chipdeck", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/lib/api/chipdeck")>()),
  checkChipDeckCandidate: native.check,
}));

const candidatePath = "C:\\Embit\\embit.cmd";
const report: ChipDeckCandidateReport = {
  executablePath: candidatePath,
  sha256: "a".repeat(64),
  version: "0.1.0-alpha.1",
  checks: [
    { command: "version", status: "passed", exitCode: 0 },
    { command: "model_help", status: "passed", exitCode: 0 },
    { command: "task_help", status: "passed", exitCode: 0 },
  ],
  blockers: [
    "business_actions_disabled",
    "public_contract_version_unverified",
    "supported_actions_unverified",
  ],
  configurationReadEnabled: false,
  configurationWriteEnabled: false,
};

function enterPath(value = candidatePath) {
  fireEvent.change(screen.getByLabelText("workbench.chipdeck.path"), {
    target: { value },
  });
}

function checkButton() {
  return screen.getByRole("button", { name: "workbench.chipdeck.check" });
}

beforeEach(() => {
  native.check.mockReset().mockResolvedValue(report);
  native.open.mockReset().mockResolvedValue(null);
});

describe("ChipDeck candidate checks", () => {
  it("requires desktop and never runs checks automatically", () => {
    render(<ChipDeckSettings desktop={false} />);
    expect(screen.getByLabelText("workbench.chipdeck.path")).toBeDisabled();
    expect(checkButton()).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "workbench.chipdeck.select" }),
    ).toBeDisabled();
    expect(screen.getByText("workbench.desktopRequired")).toBeVisible();
    expect(native.check).not.toHaveBeenCalled();
    expect(native.open).not.toHaveBeenCalled();
  });

  it("only checks an absolute candidate path after an explicit click", async () => {
    render(<ChipDeckSettings desktop />);
    enterPath("embit.cmd");
    expect(checkButton()).toBeDisabled();
    enterPath();
    expect(native.check).not.toHaveBeenCalled();
    fireEvent.click(checkButton());
    expect(await screen.findByRole("status")).toHaveTextContent(
      "workbench.chipdeck.checked",
    );
    expect(native.check).toHaveBeenCalledTimes(1);
    expect(native.check).toHaveBeenCalledWith(candidatePath);
    expect(screen.getByText(report.sha256)).toBeVisible();
    expect(screen.getByText(report.version!)).toBeVisible();
    expect(screen.getByText("workbench.chipdeck.notReady")).toBeVisible();
    expect(
      screen.getByText(
        "workbench.chipdeck.blockers.public_contract_version_unverified",
      ),
    ).toBeVisible();
    expect(
      screen.getByText(
        "workbench.chipdeck.blockers.supported_actions_unverified",
      ),
    ).toBeVisible();
    for (const action of ["read", "preview", "apply", "rollback"]) {
      expect(
        screen.getByRole("button", { name: `workbench.chipdeck.${action}` }),
      ).toBeDisabled();
    }
  });

  it("selects files without probing and leaves cancellation inert", async () => {
    render(<ChipDeckSettings desktop />);
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.chipdeck.select" }),
    );
    await waitFor(() => expect(native.open).toHaveBeenCalledTimes(1));
    expect(screen.getByLabelText("workbench.chipdeck.path")).toHaveValue("");
    native.open.mockResolvedValue(candidatePath);
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.chipdeck.select" }),
    );
    await waitFor(() =>
      expect(screen.getByLabelText("workbench.chipdeck.path")).toHaveValue(
        candidatePath,
      ),
    );
    expect(native.check).not.toHaveBeenCalled();
  });

  it("preserves the current candidate and report when file selection is cancelled", async () => {
    render(<ChipDeckSettings desktop />);
    enterPath();
    fireEvent.click(checkButton());
    await screen.findByRole("status");

    native.open.mockResolvedValueOnce(null);
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.chipdeck.select" }),
    );
    await waitFor(() => expect(native.open).toHaveBeenCalledTimes(1));

    expect(screen.getByLabelText("workbench.chipdeck.path")).toHaveValue(
      candidatePath,
    );
    expect(screen.getByRole("status")).toHaveTextContent(
      "workbench.chipdeck.checked",
    );
    expect(screen.getByText(report.sha256)).toBeVisible();
    expect(native.check).toHaveBeenCalledTimes(1);
  });

  it("deduplicates clicks and discards a response after the candidate changes", async () => {
    let complete!: (value: ChipDeckCandidateReport) => void;
    native.check.mockReturnValue(
      new Promise<ChipDeckCandidateReport>((resolve) => {
        complete = resolve;
      }),
    );
    render(<ChipDeckSettings desktop />);
    enterPath();
    const button = checkButton();
    act(() => {
      button.click();
      button.click();
    });
    expect(native.check).toHaveBeenCalledTimes(1);
    enterPath("C:\\Other\\embit.exe");
    await act(async () => complete(report));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(report.sha256)).not.toBeInTheDocument();
    expect(checkButton()).toBeEnabled();
  });

  it("clears a completed candidate report as soon as its path changes", async () => {
    render(<ChipDeckSettings desktop />);
    enterPath();
    fireEvent.click(checkButton());
    await screen.findByRole("status");
    enterPath("C:\\Other\\embit.exe");
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.queryByText(report.sha256)).not.toBeInTheDocument();
  });

  it("shows only known friendly errors and compatibility requirements", async () => {
    native.check.mockRejectedValueOnce("candidate_changed");
    render(<ChipDeckSettings desktop />);
    enterPath();
    fireEvent.click(checkButton());
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.chipdeck.errors.candidate_changed",
    );
    native.check.mockRejectedValueOnce(new Error("secret-token-from-cli"));
    fireEvent.click(checkButton());
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.chipdeck.errors.check_failed",
      ),
    );
    expect(screen.queryByText(/secret-token/)).not.toBeInTheDocument();
    native.check.mockResolvedValueOnce({
      ...report,
      blockers: ["untrusted.blocker.secret"],
    });
    fireEvent.click(checkButton());
    await screen.findByRole("status");
    expect(
      screen.getByText("workbench.chipdeck.blockers.unknown"),
    ).toBeVisible();
    expect(screen.queryByText(/untrusted/)).not.toBeInTheDocument();
  });

  it("does not apply a late check to an unmounted panel", async () => {
    let complete!: (value: ChipDeckCandidateReport) => void;
    native.check.mockReturnValue(
      new Promise<ChipDeckCandidateReport>((resolve) => {
        complete = resolve;
      }),
    );
    const view = render(<ChipDeckSettings desktop />);
    enterPath();
    fireEvent.click(checkButton());
    view.unmount();
    await act(async () => complete(report));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });
});
