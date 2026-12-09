import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  confirmCandidates,
  listSites,
  previewBookmarks,
  removeSite,
  setSchedule,
  WelfareApiError,
} from "@/lib/api/welfareCheckin";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));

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

beforeEach(() => {
  native.invoke.mockReset();
});

describe("welfare check-in API", () => {
  it("lists sites with a single-argument invoke", async () => {
    native.invoke.mockResolvedValue([site()]);

    await expect(listSites()).resolves.toEqual([site()]);
    expect(native.invoke).toHaveBeenCalledWith("welfare_checkin_list_sites");
  });

  it("treats a cancelled picker as no preview", async () => {
    native.invoke.mockResolvedValue(null);

    await expect(previewBookmarks()).resolves.toBeNull();
  });

  it("rejects extra DTO fields instead of leaking them", async () => {
    native.invoke.mockResolvedValue([site({ password: "secret" })]);

    await expect(listSites()).rejects.toMatchObject({
      code: "invalid_response",
    });
  });

  it("rejects an unknown state", async () => {
    native.invoke.mockResolvedValue([site({ state: "connected" })]);

    await expect(listSites()).rejects.toBeInstanceOf(WelfareApiError);
  });

  it("sends confirm indices and parses the created sites", async () => {
    native.invoke.mockResolvedValue([site()]);

    await expect(confirmCandidates(previewId, [2, 0])).resolves.toEqual([
      site(),
    ]);
    expect(native.invoke).toHaveBeenCalledWith(
      "welfare_checkin_confirm_candidates",
      { previewId, selectedIndices: [2, 0] },
    );
  });

  it("rejects duplicate or empty selections before invoking", async () => {
    await expect(confirmCandidates(previewId, [0, 0])).rejects.toMatchObject({
      code: "invalid_selection",
    });
    await expect(confirmCandidates(previewId, [])).rejects.toMatchObject({
      code: "invalid_selection",
    });
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("updates a schedule with the requested time and zone", async () => {
    native.invoke.mockResolvedValue(site({ localTime: "10:30" }));

    await expect(
      setSchedule(siteId, false, "10:30", "Asia/Shanghai"),
    ).resolves.toMatchObject({ localTime: "10:30" });
    expect(native.invoke).toHaveBeenCalledWith("welfare_checkin_set_schedule", {
      id: siteId,
      enabled: false,
      localTime: "10:30",
      timezone: "Asia/Shanghai",
    });
  });

  it("parses removal cleanup state", async () => {
    native.invoke.mockResolvedValue("pending_cleanup");

    await expect(removeSite(siteId)).resolves.toBe("pending_cleanup");
  });

  it("surfaces backend string errors as welfare errors", async () => {
    native.invoke.mockRejectedValue("store_io");

    await expect(listSites()).rejects.toMatchObject({ code: "store_io" });
  });
});
