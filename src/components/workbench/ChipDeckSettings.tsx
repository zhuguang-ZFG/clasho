import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { useTranslation } from "react-i18next";
import {
  checkChipDeckCandidate,
  chipDeckBlockers,
  type ChipDeckCandidateReport,
} from "@/lib/api/chipdeck";

const candidateErrors = new Set([
  "invalid_candidate_path",
  "unsupported_candidate",
  "invalid_candidate_manifest",
  "candidate_integrity_failed",
  "candidate_changed",
  "check_busy",
  "check_failed",
]);

export function ChipDeckSettings({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation();
  const [path, setPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ChipDeckCandidateReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);
  const busyRef = useRef(false);
  const revision = useRef(0);
  const absolutePath = /^(?:[a-z]:[\\/]|\\\\|\/)/i.test(path.trim());

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      revision.current += 1;
    };
  }, []);

  useEffect(() => {
    revision.current += 1;
    setReport(null);
    setError(null);
  }, [desktop]);

  const changePath = (value: string) => {
    revision.current += 1;
    setPath(value);
    setReport(null);
    setError(null);
  };

  const selectCandidate = async () => {
    if (!desktop || busyRef.current) return;
    const selectionRevision = revision.current;
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        filters: [{ name: "Embit / ChipDeck CLI", extensions: ["exe", "cmd"] }],
      });
      if (
        mounted.current &&
        revision.current === selectionRevision &&
        typeof selected === "string"
      ) {
        changePath(selected);
      }
    } catch {
      if (mounted.current && revision.current === selectionRevision)
        setError("check_failed");
    }
  };

  const checkCandidate = async () => {
    if (!desktop || busyRef.current || !absolutePath) return;
    busyRef.current = true;
    setBusy(true);
    setReport(null);
    setError(null);
    const requestRevision = revision.current;
    try {
      const result = await checkChipDeckCandidate(path.trim());
      if (mounted.current && revision.current === requestRevision)
        setReport(result);
    } catch (cause) {
      if (mounted.current && revision.current === requestRevision) {
        const code =
          typeof cause === "string"
            ? cause
            : cause instanceof Error
              ? cause.message
              : "";
        setError(candidateErrors.has(code) ? code : "check_failed");
      }
    } finally {
      busyRef.current = false;
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <div className="wb-chipdeck">
      <p>{t("workbench.chipdeck.intro")}</p>
      <p>{t("workbench.chipdeck.notReady")}</p>
      <label htmlFor="wb-chipdeck-path">{t("workbench.chipdeck.path")}</label>
      <input
        id="wb-chipdeck-path"
        type="text"
        value={path}
        disabled={!desktop}
        onChange={(event) => changePath(event.target.value)}
        placeholder={t("workbench.chipdeck.pathPlaceholder")}
        autoComplete="off"
        spellCheck={false}
        aria-describedby={
          !desktop ? "wb-chipdeck-desktop" : "wb-chipdeck-scope"
        }
      />
      <div className="wb-actions">
        <button
          type="button"
          className="wb-action"
          disabled={!desktop || busy}
          onClick={() => void selectCandidate()}
        >
          {t("workbench.chipdeck.select")}
        </button>
        <button
          type="button"
          className="wb-action"
          disabled={!desktop || busy || !absolutePath}
          onClick={() => void checkCandidate()}
        >
          {t(busy ? "workbench.chipdeck.checking" : "workbench.chipdeck.check")}
        </button>
      </div>
      {!desktop && (
        <p id="wb-chipdeck-desktop">{t("workbench.desktopRequired")}</p>
      )}
      <p id="wb-chipdeck-scope">{t("workbench.chipdeck.scope")}</p>
      {error && <p role="alert">{t(`workbench.chipdeck.errors.${error}`)}</p>}
      {report && (
        <div>
          <p role="status">{t("workbench.chipdeck.checked")}</p>
          <dl className="wb-facts">
            <div>
              <dt>{t("workbench.chipdeck.path")}</dt>
              <dd>{report.executablePath}</dd>
            </div>
            <div>
              <dt>{t("workbench.chipdeck.version")}</dt>
              <dd>{report.version ?? t("workbench.unknown")}</dd>
            </div>
            <div>
              <dt>{t("workbench.chipdeck.sha256")}</dt>
              <dd>{report.sha256}</dd>
            </div>
            {report.checks.map((check) => (
              <div key={check.command}>
                <dt>{t(`workbench.chipdeck.commands.${check.command}`)}</dt>
                <dd>
                  {t(`workbench.chipdeck.statuses.${check.status}`)}
                  {check.exitCode !== null &&
                    ` (${t("workbench.chipdeck.exitCode")}: ${check.exitCode})`}
                </dd>
              </div>
            ))}
          </dl>
          <p>{t("workbench.chipdeck.fingerprintNote")}</p>
          <ul>
            {report.blockers.map((blocker, index) => (
              <li key={`${blocker}-${index}`}>
                {t(
                  `workbench.chipdeck.blockers.${chipDeckBlockers.some((known) => known === blocker) ? blocker : "unknown"}`,
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div
        className="wb-actions"
        aria-label={t("workbench.chipdeck.businessActions")}
      >
        {["read", "preview", "apply", "rollback"].map((action) => (
          <button
            key={action}
            type="button"
            className="wb-action"
            disabled
            aria-describedby="wb-chipdeck-business-disabled"
          >
            {t(`workbench.chipdeck.${action}`)}
          </button>
        ))}
      </div>
      <p id="wb-chipdeck-business-disabled">
        {t("workbench.chipdeck.businessDisabled")}
      </p>
    </div>
  );
}
