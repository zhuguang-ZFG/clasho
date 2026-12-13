import {
  lazy,
  Suspense,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { isTauri } from "@tauri-apps/api/core";
import {
  ArrowLeft,
  ChevronRight,
  CircleMinus,
  Database,
  FileText,
  Route,
  Settings2,
  Terminal,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import clashoMark from "@/assets/icons/clasho-mark.svg";
import type { CompatibilityEntry } from "@/App";
import { DeepLinkImportDialog } from "@/components/DeepLinkImportDialog";
import { WindowControls } from "@/components/shell/WindowControls";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTrayNavigation } from "@/hooks/useTrayNavigation";
import {
  readerGeometryEpoch,
  readWorkbenchSnapshot,
  workbenchSections,
  type WorkbenchSection as Area,
  type WorkbenchSnapshot,
} from "@/lib/api/workbench";
import { setZoom, stepZoom } from "@/lib/interfacePrefs";
import { DRAG_REGION_ATTR, isLinux, isWindows } from "@/lib/platform";
import { usePiCurrentState } from "@/lib/query/pi";
import { useSettingsQuery } from "@/lib/query/settings";
import { markClashoOnboardingSeen } from "@/lib/api/onboarding";
import { isTextEditableTarget } from "@/utils/domUtils";
import { ChannelsPane } from "./ChannelsPane";
import { OnboardingDialog } from "./OnboardingDialog";
import { ReaderPane, type LeaveReader } from "./ReaderPane";
import { WorkbenchSettings } from "./WorkbenchSettings";
import { ManagedBackendCard } from "./ManagedBackendCard";
import { PiTakeoverCard } from "./PiTakeoverCard";
import "./workbench.css";

const CompatibilityTools = lazy(() => import("@/App"));
const AgentWorkbenchPane = lazy(() => import("./AgentWorkbenchPane"));

const areaIcons = {
  agent: Terminal,
  channels: Database,
  documents: FileText,
  settings: Settings2,
} satisfies Record<Area, typeof Terminal>;
const offlineSections = workbenchSections.map((id) => ({
  id,
  label: `workbench.${id}` as const,
  reason: null,
}));
type AgentClient = "pi" | "omp";

const agentNames = { pi: "Pi", omp: "Oh My Pi (OMP)" } as const;
const agentClients = ["pi", "omp"] as const;

function WorkbenchWindowControls() {
  const { data } = useSettingsQuery();
  const linux = isLinux();
  const custom = isWindows() || (linux && data?.useAppWindowControls === true);
  useEffect(() => {
    if (!linux || !data) return;
    void getCurrentWindow()
      .setDecorations(!custom)
      .catch((error) => {
        console.error("Failed to update window decorations", error);
      });
  }, [linux, Boolean(data), custom]);
  return custom ? (
    <div className="wb-window">
      <WindowControls />
    </div>
  ) : null;
}

export function Workbench({
  initialSnapshot,
}: {
  initialSnapshot: WorkbenchSnapshot | null;
}) {
  const { t } = useTranslation();
  const desktop = isTauri();
  const hasLocalSessions = desktop && isWindows();
  const settingsQuery = useSettingsQuery();
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [onboardingDismissed, setOnboardingDismissed] = useState(false);
  const [snapshot, setSnapshot] = useState(initialSnapshot);
  const [readingSnapshot, setReadingSnapshot] = useState(false);
  const sections = snapshot?.navigation.sections ?? offlineSections;
  const [area, setArea] = useState<Area>(
    initialSnapshot?.navigation.activeSection ?? "agent",
  );
  const [entry, setEntry] = useState<CompatibilityEntry | null>(null);
  const [agent, setAgent] = useState<AgentClient>("pi");
  const [showAgentDetail, setShowAgentDetail] = useState(false);
  const [readClients, setReadClients] = useState<
    Partial<Record<AgentClient, true>>
  >({});
  const currentState = usePiCurrentState(false, agent);
  const returnArea = useRef<Exclude<Area, "settings">>("agent");
  const leaveGuard = useRef<((proceed: () => void) => void) | null>(null);
  const leaveReader = useRef<LeaveReader | null>(null);
  const closeReader = async () => (await leaveReader.current?.()) ?? true;
  const heading = useRef<HTMLHeadingElement>(null);
  const agentHeading = useRef<HTMLHeadingElement>(null);
  const content = useRef<HTMLElement>(null);
  const nav = useRef<HTMLElement>(null);
  const scroll = useRef<Partial<Record<Area, number>>>({});
  const shortcuts = useRef<(event: KeyboardEvent) => void>(() => {});
  const focusAgent = useRef<"detail" | "list" | null>(null);
  const readerEpoch = desktop ? readerGeometryEpoch(snapshot) : null;
  const showReader = area === "documents" && readerEpoch !== null && !entry;

  const navigate = (next: Area, tools: CompatibilityEntry | null = null) => {
    if (next === area && tools === entry) return;
    const commit = () => {
      if (content.current) scroll.current[area] = content.current.scrollTop;
      if (next === "settings" && area !== "settings") returnArea.current = area;
      setEntry(tools);
      setArea(next);
    };
    if (leaveReader.current) {
      void closeReader().then((released) => {
        if (released) commit();
      });
    } else if (entry && leaveGuard.current) leaveGuard.current(commit);
    else commit();
  };

  const completeOnboarding = async (destination?: "backends") => {
    await markClashoOnboardingSeen();
    setOnboardingOpen(false);
    setOnboardingDismissed(true);
    // The flag is already persisted; a failed settings refresh must not keep
    // the completed setup open or block the requested destination.
    void settingsQuery.refetch().catch(() => undefined);
    if (destination === "backends") navigate("settings");
  };

  useEffect(() => {
    if (onboardingDismissed) return;
    if (!settingsQuery.data) return;
    if (settingsQuery.data.clashoOnboardingSeen === true) return;
    setOnboardingOpen(true);
  }, [settingsQuery.data, onboardingDismissed]);

  useTrayNavigation(
    (navigation) => navigate("settings", { kind: "tray", navigation }),
    desktop,
  );

  useLayoutEffect(() => {
    if (content.current) content.current.scrollTop = scroll.current[area] ?? 0;
    const target = showReader
      ? nav.current?.querySelector<HTMLButtonElement>(
          '[data-workbench-section="documents"]',
        )
      : heading.current;
    target?.focus({ preventScroll: true });
  }, [area, entry, showReader]);

  useLayoutEffect(() => {
    if (focusAgent.current === "detail") agentHeading.current?.focus();
    if (focusAgent.current === "list") {
      content.current
        ?.querySelector<HTMLButtonElement>('.wb-agent-row[aria-pressed="true"]')
        ?.focus();
    }
    focusAgent.current = null;
  }, [agent, showAgentDetail]);

  const selectAgent = (client: AgentClient) => {
    if (showAgentDetail && agent === client) {
      agentHeading.current?.focus();
      return;
    }
    focusAgent.current = "detail";
    setAgent(client);
    setShowAgentDetail(true);
  };
  const closeAgent = () => {
    focusAgent.current = "list";
    setShowAgentDetail(false);
  };

  shortcuts.current = (event) => {
    const target = event.target;
    if (event.defaultPrevented || event.altKey || isTextEditableTarget(target))
      return;
    if (target instanceof Element && target.closest('[role="dialog"]')) return;
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey) {
      const next =
        event.key === ","
          ? "settings"
          : /^[1-6]$/.test(event.key)
            ? sections[Number(event.key) - 1]?.id
            : undefined;
      if (next) {
        event.preventDefault();
        navigate(next);
      }
      if (!entry && ["=", "+", "-", "0"].includes(event.key)) {
        event.preventDefault();
        if (event.key === "0") setZoom(1);
        else stepZoom(event.key === "-" ? -1 : 1);
      }
    } else if (
      event.key === "F6" &&
      !entry &&
      !event.ctrlKey &&
      !event.metaKey
    ) {
      const activeArea = nav.current?.querySelector<HTMLButtonElement>(
        '[aria-current="page"]',
      );
      // The native accelerator owns the mounted reader's focus cycle. If no
      // reader is active yet, let the fallback controls return to navigation.
      if (showReader) {
        event.preventDefault();
        activeArea?.focus();
        return;
      }
      const list = content.current?.querySelector<HTMLButtonElement>(
        '.wb-agent-row[aria-pressed="true"]',
      );
      const candidates: Array<HTMLElement | null | undefined> = [
        activeArea,
        list,
        area === "agent" ? agentHeading.current : heading.current,
      ];
      const stops = candidates.filter(
        (element): element is HTMLElement => !!element?.getClientRects().length,
      );
      if (!stops.length) return;
      const index = stops.findIndex(
        (element) => element === document.activeElement,
      );
      const offset = event.shiftKey ? (index < 0 ? 0 : -1) : 1;
      event.preventDefault();
      stops[(index + offset + stops.length) % stops.length]?.focus();
    } else if (
      event.key === "Escape" &&
      !entry &&
      !event.ctrlKey &&
      !event.metaKey
    ) {
      if (area === "settings") {
        event.preventDefault();
        navigate(returnArea.current);
      } else if (area === "agent" && showAgentDetail) {
        event.preventDefault();
        closeAgent();
      }
    }
  };
  useEffect(() => {
    const listener = (event: KeyboardEvent) => shortcuts.current(event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, []);

  const activeSection = sections.find(({ id }) => id === area);
  const title = t(activeSection?.label ?? `workbench.${area}`);
  const stateLabel = readingSnapshot
    ? t("common.loading")
    : t("workbench.unknown");
  const missingSnapshotReason = readingSnapshot
    ? t("common.loading")
    : t(desktop ? "workbench.snapshotReadError" : "workbench.desktopRequired");
  useEffect(() => {
    document.title = `${title} · Convia`;
  }, [title]);

  const readRequested = readClients[agent] === true;
  const fetching = readRequested && currentState.isFetching;
  const readFailed = readRequested && currentState.isError && !fetching;
  const provider =
    readRequested && currentState.isSuccess && !fetching
      ? currentState.data.defaultProviderId
      : null;
  const model =
    readRequested && currentState.isSuccess && !fetching
      ? currentState.data.defaultModelId
      : null;

  return (
    <div className="wb" data-clasho-workbench>
      <header className="wb-top" {...DRAG_REGION_ATTR}>
        <div className="wb-brand" {...DRAG_REGION_ATTR}>
          <img
            src={clashoMark}
            alt=""
            width="28"
            height="28"
            draggable={false}
          />
          <span {...DRAG_REGION_ATTR}>{t("app.title")}</span>
        </div>
        <span className="wb-top-section" {...DRAG_REGION_ATTR}>
          {title}
        </span>
        <div className="wb-statuses" {...DRAG_REGION_ATTR} aria-live="polite">
          {([["workbench.gateway", Route, snapshot?.gateway]] as const).map(
            ([label, Icon, service]) => {
              const explanation = service
                ? t(service.explanation)
                : missingSnapshotReason;
              return (
                <div
                  className="wb-status"
                  key={label}
                  data-state={
                    service?.state ?? (readingSnapshot ? "loading" : "unknown")
                  }
                  title={explanation}
                >
                  <Icon aria-hidden="true" />
                  <span>{t(label)}</span>
                  <strong>
                    {service ? t(`workbench.${service.state}`) : stateLabel}
                  </strong>
                  <span className="sr-only">{explanation}</span>
                </div>
              );
            },
          )}
          {desktop && !snapshot && (
            <button
              type="button"
              className="wb-back"
              disabled={readingSnapshot}
              onClick={async () => {
                setReadingSnapshot(true);
                try {
                  setSnapshot(await readWorkbenchSnapshot());
                } catch {
                  setSnapshot(null);
                } finally {
                  setReadingSnapshot(false);
                }
              }}
            >
              {t("common.retry")}
            </button>
          )}
        </div>
        {desktop && <WorkbenchWindowControls />}
      </header>
      <nav className="wb-nav" aria-label={t("nav.mainLabel")} ref={nav}>
        <a
          className="wb-skip"
          href={entry ? "#content-area" : "#workbench-content"}
        >
          {t("nav.skipToContent")}
        </a>
        <p className="wb-nav-caption">{t("workbench.area")}</p>
        {sections.map(({ id, label: labelKey, reason }, index) => {
          const Icon = areaIcons[id];
          const label = t(labelKey);
          return (
            <button
              className="wb-nav-item"
              type="button"
              key={id}
              data-workbench-section={id}
              aria-label={label}
              title={reason ? `${label} · ${t(reason)}` : label}
              aria-current={id === area ? "page" : undefined}
              aria-keyshortcuts={`Control+${index + 1}`}
              onClick={() => navigate(id)}
            >
              <Icon aria-hidden="true" />
              <span>{label}</span>
            </button>
          );
        })}
        <p className="wb-nav-foot">{t("workbench.keyboardHint")}</p>
      </nav>
      {entry ? (
        <div className="wb-tools">
          <div className="wb-tools-header">
            <button
              type="button"
              className="wb-back"
              onClick={() => navigate("settings")}
            >
              <ArrowLeft aria-hidden="true" /> {t("common.back")}
            </button>
            <h1 ref={heading} tabIndex={-1}>
              {t(
                entry.kind === "usage"
                  ? "nav.usage"
                  : entry.kind === "preferences"
                    ? "workbench.preferences"
                    : "workbench.tools",
              )}
            </h1>
          </div>
          <Suspense
            fallback={
              <p className="wb-page" role="status">
                {t("common.loading")}
              </p>
            }
          >
            <CompatibilityTools embedded={{ entry, leaveGuard }} />
          </Suspense>
        </div>
      ) : (
        <main
          className={`wb-content${showReader ? " wb-reader-content" : ""}`}
          id="workbench-content"
          ref={content}
          tabIndex={-1}
        >
          <div className={`wb-page${showReader ? " wb-reader-page" : ""}`}>
            <header className={showReader ? "wb-reader-heading" : "wb-heading"}>
              <h1 ref={heading} tabIndex={-1}>
                {title}
              </h1>
              {area === "agent" && (
                <p>
                  {t(
                    hasLocalSessions
                      ? "workbench.sessions.intro"
                      : "workbench.agentIntro",
                  )}
                </p>
              )}
              {area === "settings" && <p>{t("workbench.settingsIntro")}</p>}
            </header>
            {area === "agent" && hasLocalSessions && (
              <Suspense fallback={<p role="status">{t("common.loading")}</p>}>
                <AgentWorkbenchPane />
              </Suspense>
            )}
            {area === "agent" && <ManagedBackendCard desktop={desktop} />}
            {area === "agent" && agent === "pi" && (
              <PiTakeoverCard desktop={desktop} />
            )}
            {area === "agent" && (
              <div className="wb-agent" data-agent-detail={showAgentDetail}>
                <section
                  className="wb-agent-list"
                  aria-labelledby="wb-agent-list-title"
                >
                  <h2 id="wb-agent-list-title">{t("workbench.agentList")}</h2>
                  {agentClients.map((client) => (
                    <button
                      type="button"
                      className="wb-agent-row"
                      key={client}
                      aria-pressed={client === agent}
                      onClick={() => selectAgent(client)}
                    >
                      <Terminal aria-hidden="true" />
                      <span>{agentNames[client]}</span>
                      <span>{t("workbench.agentScope")}</span>
                      <ChevronRight aria-hidden="true" />
                    </button>
                  ))}
                </section>
                <section className="wb-card" aria-labelledby="wb-agent-title">
                  <button
                    type="button"
                    className="wb-back wb-agent-back"
                    onClick={closeAgent}
                  >
                    <ArrowLeft aria-hidden="true" /> {t("common.back")}
                  </button>
                  <h2 id="wb-agent-title" ref={agentHeading} tabIndex={-1}>
                    {agentNames[agent]}
                  </h2>
                  <p id="wb-read-note">{t("workbench.agentReadNote")}</p>
                  <dl className="wb-facts" aria-live="polite">
                    <div>
                      <dt>{t("usage.model")}</dt>
                      <dd>
                        {fetching
                          ? t("common.loading")
                          : model?.trim()
                            ? model
                            : t("workbench.unknown")}
                      </dd>
                    </div>
                    <div>
                      <dt>{t("workbench.provider")}</dt>
                      <dd>
                        {fetching
                          ? t("common.loading")
                          : (provider ?? t("workbench.unknown"))}
                      </dd>
                    </div>
                    <div>
                      <dt>{t("workbench.verification")}</dt>
                      <dd>{t("workbench.unknown")}</dd>
                    </div>
                  </dl>
                  {readFailed && (
                    <p role="alert">{t("workbench.agentReadError")}</p>
                  )}
                  <button
                    type="button"
                    className="wb-action"
                    aria-describedby={
                      desktop ? "wb-read-note" : "wb-desktop-required"
                    }
                    aria-disabled={!desktop || fetching}
                    onClick={() => {
                      if (!desktop || fetching) return;
                      if (!readRequested)
                        setReadClients({ ...readClients, [agent]: true });
                      void currentState.refetch();
                    }}
                  >
                    {t("workbench.agentRead")}
                  </button>
                  {!desktop && (
                    <p id="wb-desktop-required">
                      {t("workbench.desktopRequired")}
                    </p>
                  )}
                </section>
              </div>
            )}
            {area === "channels" && (
              <ChannelsPane
                desktop={desktop}
                onNavigateSettings={() => navigate("settings")}
              />
            )}
            {area === "settings" && (
              <>
                <button
                  type="button"
                  className="wb-back"
                  onClick={() => navigate(returnArea.current)}
                >
                  <ArrowLeft aria-hidden="true" />{" "}
                  {t("workbench.backToWorkbench")}
                </button>
                {!desktop && (
                  <p id="wb-settings-desktop">
                    {t("workbench.desktopRequired")}
                  </p>
                )}
                <WorkbenchSettings
                  desktop={desktop}
                  snapshot={snapshot}
                  openEditor={(kind) => navigate("settings", { kind })}
                  onNavigateToAgent={() => navigate("agent")}
                  onOpenOnboarding={() => setOnboardingOpen(true)}
                />
              </>
            )}
            {showReader && (
              <ReaderPane geometryEpoch={readerEpoch} leave={leaveReader} />
            )}
            {area !== "agent" &&
              area !== "settings" &&
              area !== "channels" &&
              !showReader && (
                <section className="wb-card wb-status-card">
                  <h2>
                    <CircleMinus aria-hidden="true" />{" "}
                    {activeSection?.reason
                      ? t("workbench.unavailable")
                      : stateLabel}
                  </h2>
                  <p>
                    {activeSection?.reason
                      ? t(activeSection.reason)
                      : missingSnapshotReason}
                  </p>
                </section>
              )}
          </div>
        </main>
      )}
      {desktop && <DeepLinkImportDialog beforeOpen={closeReader} />}
      <OnboardingDialog open={onboardingOpen} onDone={completeOnboarding} />
    </div>
  );
}
