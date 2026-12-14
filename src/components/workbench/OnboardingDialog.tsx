import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  legacyImportErrorKey,
  previewLegacyImport,
  type LegacyImportPreview,
} from "@/lib/api/onboarding";
import "./onboarding.css";

/**
 * First-run setup with a read-only legacy SQL preview. The preview reads an
 * exported dump only and never writes the live database.
 */
export function OnboardingDialog({
  open,
  onDone,
}: {
  open: boolean;
  onDone: () => Promise<void>;
}) {
  const { t } = useTranslation();
  const [preview, setPreview] = useState<LegacyImportPreview | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [errorKey, setErrorKey] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setPreview(null);
    setErrorKey(null);
  }, [open]);

  const runPreview = async () => {
    setPreviewing(true);
    setPreview(null);
    setErrorKey(null);
    try {
      const result = await previewLegacyImport();
      setPreview(result);
    } catch (error) {
      setErrorKey(legacyImportErrorKey(error));
    } finally {
      setPreviewing(false);
    }
  };

  const finish = async () => {
    setSaving(true);
    setErrorKey(null);
    try {
      await onDone();
    } catch {
      setErrorKey("workbench.onboarding.saveFailed");
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !previewing && !saving) void finish();
      }}
    >
      <DialogContent className="wb-onboarding-dialog max-w-2xl">
        <DialogHeader>
          <DialogTitle>{t("workbench.onboarding.title")}</DialogTitle>
          <DialogDescription>
            {t("workbench.onboarding.intro")}
          </DialogDescription>
        </DialogHeader>

        <div className="wb-onboarding-body">
          <div className="wb-onboarding-options">
            <section className="wb-onboarding-option">
              <h3>{t("workbench.onboarding.previewTitle")}</h3>
              <p>{t("workbench.onboarding.previewBody")}</p>
              <button
                type="button"
                className="wb-action"
                disabled={previewing || saving}
                onClick={() => void runPreview()}
              >
                {previewing
                  ? t("common.loading")
                  : t("workbench.onboarding.previewAction")}
              </button>
              {preview && (
                <div aria-live="polite">
                  <p>
                    {t("workbench.onboarding.previewSummary", {
                      name: preview.sourceName,
                      rows: preview.totalRows,
                    })}
                  </p>
                  <ul>
                    {preview.tables.map((table) => (
                      <li key={table.name}>
                        {t("workbench.onboarding.previewRow", {
                          name: table.name,
                          rows: table.rows,
                        })}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              <button
                type="button"
                className="wb-action"
                disabled
                aria-describedby="wb-onboarding-apply-reason"
              >
                {t("workbench.onboarding.applyUnavailable")}
              </button>
              <p id="wb-onboarding-apply-reason">
                {t("workbench.onboarding.applyReason")}
              </p>
            </section>
          </div>

          {errorKey && <p role="alert">{t(errorKey)}</p>}
        </div>

        <DialogFooter>
          <button
            type="button"
            className="wb-action"
            disabled={saving || previewing}
            onClick={() => void finish()}
          >
            {t("workbench.onboarding.skip")}
          </button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
