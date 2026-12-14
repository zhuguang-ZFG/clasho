import { beforeEach, describe, expect, it, vi } from "vitest";
import { checkChipDeckCandidate } from "@/lib/api/chipdeck";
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

function report() {
  return {
    executablePath: "C:\\Embit\\embit.cmd",
    sha256: "a".repeat(64),
    version: "0.1.0-alpha.1",
    checks: [
      { command: "version", status: "passed", exitCode: 0 },
      { command: "model_help", status: "passed", exitCode: 0 },
      { command: "task_help", status: "failed", exitCode: 1 },
    ],
    blockers: ["business_actions_disabled"],
    configurationReadEnabled: false,
    configurationWriteEnabled: false,
  };
}

beforeEach(() => invoke.mockReset());

describe("ChipDeck read-only candidate API", () => {
  it("sends only an explicit executable path and validates the report", async () => {
    const value = report();
    invoke.mockResolvedValue(value);
    expect(await checkChipDeckCandidate(value.executablePath)).toEqual(value);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("check_chipdeck_candidate", {
      executablePath: value.executablePath,
    });
  });

  it("accepts the public contract and supported actions blockers", async () => {
    const value = {
      ...report(),
      blockers: [
        "public_contract_version_unverified",
        "supported_actions_unverified",
      ],
    };
    invoke.mockResolvedValue(value);
    expect(await checkChipDeckCandidate(value.executablePath)).toEqual(value);
  });

  it("provides translations for both additional blockers in every locale", () => {
    const locales = [de, en, ja, ko, ru, tr, zh, zhTW];
    for (const locale of locales) {
      expect(
        locale.workbench.chipdeck.blockers.public_contract_version_unverified,
      ).toBeTruthy();
      expect(
        locale.workbench.chipdeck.blockers.supported_actions_unverified,
      ).toBeTruthy();
      expect(
        locale.workbench.chipdeck.blockers.public_contract_version_unverified,
      ).not.toBe(
        "workbench.chipdeck.blockers.public_contract_version_unverified",
      );
      expect(
        locale.workbench.chipdeck.blockers.supported_actions_unverified,
      ).not.toBe("workbench.chipdeck.blockers.supported_actions_unverified");
    }
  });

  it.each([
    { configurationReadEnabled: true },
    { configurationWriteEnabled: true },
    { sha256: "invalid" },
    { checks: [] },
    { checks: [{ command: "list", status: "passed", exitCode: 0 }] },
    { checks: [report().checks[0], report().checks[0], report().checks[2]] },
    { blockers: [17] },
  ])(
    "rejects an incompatible or business-enabled report: %j",
    async (change) => {
      invoke.mockResolvedValue({ ...report(), ...change });
      await expect(
        checkChipDeckCandidate(report().executablePath),
      ).rejects.toThrow("invalid_candidate_report");
    },
  );
});
