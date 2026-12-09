import { render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ReaderPane,
  type LeaveReader,
} from "@/components/workbench/ReaderPane";

const host = vi.hoisted(() => ({
  listen: vi.fn(),
  mount: vi.fn(),
  updateArea: vi.fn(),
  unmount: vi.fn(),
}));

vi.mock("@/lib/api/readerHost", () => ({ readerHost: host }));

const viewport = {
  left: 0,
  top: 0,
  right: 300,
  bottom: 200,
  width: 300,
  height: 200,
};
let rect = { ...viewport } as DOMRect;

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () =>
      ({ ...rect, x: rect.left, y: rect.top, toJSON: () => rect }) as DOMRect,
  );
  host.listen.mockResolvedValue(() => {});
  host.mount.mockResolvedValue({ mountId: "mount-1", generation: 1 });
  host.unmount.mockResolvedValue({ released: true });
});

afterEach(() => {
  vi.restoreAllMocks();
  host.listen.mockReset();
  host.mount.mockReset();
  host.updateArea.mockReset();
  host.unmount.mockReset();
});

describe("ReaderPane", () => {
  it("retries a stale layout during a resize instead of closing the reader", async () => {
    host.updateArea
      .mockRejectedValueOnce({
        reason: "layout_invalid",
        explanation: "The preview layout is no longer current.",
        geometryEpoch: 0,
      })
      .mockResolvedValue(undefined);
    const leave: { current: LeaveReader | null } = { current: null };
    const view = render(<ReaderPane geometryEpoch={0} leave={leave} />);
    await waitFor(() => expect(host.mount).toHaveBeenCalledTimes(1));

    // The CSS viewport catches up one frame after the native window resizes.
    rect = {
      ...viewport,
      right: 320,
      bottom: 220,
      width: 320,
      height: 220,
    } as DOMRect;
    window.dispatchEvent(new Event("resize"));

    await waitFor(() => expect(host.updateArea).toHaveBeenCalledTimes(2));
    expect(host.unmount).not.toHaveBeenCalled();
    expect(view.container.querySelector("[role='alert']")).toBeNull();
  });
});
