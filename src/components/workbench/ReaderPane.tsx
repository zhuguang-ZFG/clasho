import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { readerHost, type ReaderArea } from "@/lib/api/readerHost";

export type LeaveReader = () => Promise<boolean>;

type PaneStatus = "loading" | "shown" | "closed" | "failed" | "releasing";

function measure(
  element: HTMLElement,
  epoch: number,
  revision: number,
): ReaderArea {
  const rect = element.getBoundingClientRect();
  const x = Math.max(0, rect.left);
  const y = Math.max(0, rect.top);
  return {
    x,
    y,
    width: Math.max(0, Math.min(window.innerWidth, rect.right) - x),
    height: Math.max(0, Math.min(window.innerHeight, rect.bottom) - y),
    geometryEpoch: epoch,
    layoutRevision: revision,
  };
}

function sameArea(a: ReaderArea | undefined, b: ReaderArea) {
  return (
    a?.geometryEpoch === b.geometryEpoch &&
    a.x === b.x &&
    a.y === b.y &&
    a.width === b.width &&
    a.height === b.height
  );
}

export function ReaderPane({
  geometryEpoch,
  leave,
}: {
  geometryEpoch: number;
  leave: React.MutableRefObject<LeaveReader | null>;
}) {
  const { t } = useTranslation();
  const area = useRef<HTMLDivElement>(null);
  const epoch = useRef(geometryEpoch);
  const sequence = useRef(0);
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState<PaneStatus>("loading");

  useEffect(() => {
    if (area.current) area.current.inert = status === "shown";
  }, [status]);

  useEffect(() => {
    const element = area.current;
    if (!element) return;
    let disposed = false;
    let leaving = false;
    let mountId: string | undefined;
    let frame = 0;
    let revision = 0;
    let lastArea: ReaderArea | undefined;
    let layoutPending = false;
    let layoutAgain = false;
    let acceptingMount = false;
    let retiredId: string | undefined;
    let stopListening: (() => void) | undefined;
    let resolveReleased: (() => void) | undefined;
    let releaseTask: Promise<boolean> | undefined;
    let opening: Promise<void> | undefined;

    const show = (value: PaneStatus) => {
      if (!disposed) setStatus(value);
    };
    const updateEpoch = (next: unknown) => {
      if (
        typeof next === "number" &&
        Number.isSafeInteger(next) &&
        next > epoch.current
      ) {
        epoch.current = next;
        return true;
      }
      return false;
    };
    const newerEpoch = (error: unknown) =>
      error !== null &&
      typeof error === "object" &&
      "reason" in error &&
      error.reason === "layout_invalid" &&
      "geometryEpoch" in error &&
      updateEpoch(error.geometryEpoch);

    const layout = async () => {
      if (disposed || leaving || !mountId) return;
      if (layoutPending) {
        layoutAgain = true;
        return;
      }
      const next = measure(element, epoch.current, revision + 1);
      if (sameArea(lastArea, next)) return;
      const id = mountId;
      revision += 1;
      layoutPending = true;
      try {
        await readerHost.updateArea(id, next);
        lastArea = next;
      } catch (error) {
        if (leaving || disposed || mountId !== id) return;
        if (newerEpoch(error) || epoch.current !== next.geometryEpoch) {
          layoutAgain = true;
        } else if (await close()) {
          show("failed");
        }
      } finally {
        layoutPending = false;
        if (layoutAgain) {
          layoutAgain = false;
          schedule();
        }
      }
    };

    function schedule() {
      if (frame || disposed || leaving) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        void layout();
      });
    }

    async function release(id: string) {
      let timer = 0;
      const closed = new Promise<boolean>((resolve) => {
        resolveReleased = () => resolve(true);
        timer = window.setTimeout(() => resolve(false), 8000);
      });
      try {
        const { released } = await readerHost.unmount(
          id,
          disposed ? "reload" : "navigate",
        );
        return released || (await closed);
      } finally {
        window.clearTimeout(timer);
        resolveReleased = undefined;
      }
    }

    function close() {
      if (releaseTask) return releaseTask;
      leaving = true;
      show("releasing");
      releaseTask = (async () => {
        if (!mountId) await opening;
        if (mountId) {
          try {
            if (!(await release(mountId))) {
              show("failed");
              return false;
            }
          } catch {
            show("failed");
            return false;
          }
          mountId = undefined;
        }
        show("closed");
        return true;
      })().finally(() => {
        releaseTask = undefined;
      });
      return releaseTask;
    }
    leave.current = close;

    const observer = new ResizeObserver(schedule);
    // The container may move without changing its own width/height.
    observer.observe(element);
    const page = element.parentElement;
    if (page) observer.observe(page);
    window.addEventListener("resize", schedule);
    window.addEventListener("scroll", schedule, true);
    show("loading");
    opening = (async () => {
      try {
        const off = await readerHost.listen((notice) => {
          if (notice.sequence <= sequence.current) return;
          sequence.current = notice.sequence;
          if (updateEpoch(notice.geometryEpoch)) schedule();
          const next = notice.state;
          if (next.state === "idle") return;
          if (next.state === "mounting" && !mountId && acceptingMount)
            mountId = next.mountId;
          if (next.mountId !== mountId) return;
          if (next.state === "released" || next.state === "failed") {
            retiredId = next.mountId;
            mountId = undefined;
            resolveReleased?.();
            if (!leaving) show(next.state === "failed" ? "failed" : "closed");
          }
        });
        if (disposed) {
          off();
          return;
        }
        stopListening = off;
        // Retake the rectangle when a resize supersedes the snapshot epoch.
        for (;;) {
          if (leaving) return;
          const next = measure(element, epoch.current, ++revision);
          acceptingMount = true;
          try {
            const receipt = await readerHost.mount(next);
            if (retiredId === receipt.mountId) return;
            mountId = receipt.mountId;
            lastArea = next;
            if (!leaving) {
              show("shown");
              schedule();
            }
            return;
          } catch (error) {
            if (!newerEpoch(error) && epoch.current === next.geometryEpoch)
              throw error;
          } finally {
            acceptingMount = false;
          }
        }
      } catch {
        if (!leaving) show("failed");
      }
    })();

    return () => {
      disposed = true;
      if (leave.current === close) leave.current = null;
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", schedule);
      window.removeEventListener("scroll", schedule, true);
      void close().finally(() => stopListening?.());
    };
  }, [attempt, leave]);

  return (
    <div className="wb-reader-region" ref={area}>
      {status !== "shown" && (
        <section className="wb-card" aria-live="polite">
          {status === "loading" || status === "releasing" ? (
            <p>
              {status === "releasing"
                ? t("workbench.readerReleasing")
                : t("common.loading")}
            </p>
          ) : (
            <>
              <p role={status === "failed" ? "alert" : undefined}>
                {status === "failed"
                  ? t("workbench.readerFailed")
                  : t("workbench.readerClosed")}
              </p>
              <button
                className="wb-action"
                type="button"
                onClick={async () => {
                  if (await leave.current?.()) setAttempt((value) => value + 1);
                }}
              >
                {status === "failed"
                  ? t("common.retry")
                  : t("workbench.readerOpen")}
              </button>
            </>
          )}
        </section>
      )}
    </div>
  );
}
