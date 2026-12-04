// Shown when the window is closed while work is running. The host refused the close; this
// says what is running and lets the user keep working or stop it and close.

import { useMemo, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { api, errorMessage } from "@/lib/api";
import { useApp } from "@/lib/store";
import { fileName, jobKindLabel, pluralize } from "@/lib/utils";
import { Button, Dialog, DialogContent, DialogFooter, Spinner } from "@/components/ui";
import { t } from "@/lib/i18n";

export function CloseGuard() {
  const busy = useApp((s) => s.closeBlocked);
  const setBusy = useApp((s) => s.setCloseBlocked);
  // Select the stable array and derive from it: a selector returning a new array on every
  // read makes the store notify forever (React error 185).
  const allJobs = useApp((s) => s.jobs);
  const jobs = useMemo(() => allJobs.filter((j) => j.status === "running" || j.status === "queued"), [allJobs]);
  const toast = useApp((s) => s.toast);
  const [closing, setClosing] = useState(false);

  const close = async () => {
    setClosing(true);
    try {
      await api.closeApp(true);
    } catch (e) {
      toast({ tone: "warning", title: t("Not closed yet"), detail: errorMessage(e) });
      setClosing(false);
    }
  };

  return (
    <Dialog open={!!busy} onOpenChange={(o) => !o && !closing && setBusy(null)}>
      <DialogContent title={t("Work is still running")} description={t("Closing now would interrupt it.")}>
        <div className="flex items-start gap-3 text-xs">
          <AlertTriangle size={18} className="mt-0.5 shrink-0 text-warning" />
          <div className="min-w-0 flex-1">
            {jobs.length > 0 && (
              <>
                <p className="font-medium">{t("{count} in progress", { count: pluralize(jobs.length, "job") })}</p>
                <ul className="mt-1 space-y-0.5 text-fg-muted">
                  {jobs.slice(0, 6).map((j) => (
                    <li key={j.id} className="truncate">
                      {jobKindLabel[j.kind]} · {fileName(j.source)} · {j.status === "queued" ? t("queued") : t(j.progress.phase || "running")}
                    </li>
                  ))}
                  {jobs.length > 6 && <li>{t("and {n} more", { n: jobs.length - 6 })}</li>}
                </ul>
              </>
            )}
            {!!busy?.operations && <p className={jobs.length ? "mt-2" : ""}>{t("{count} finishing; closing waits for them.", { count: pluralize(busy.operations, "file operation") })}</p>}
            <p className="mt-3 text-fg-muted">
              {t("If you close now, jobs stop at a safe point and remove their unfinished output. Your original mailboxes are never changed.")}
            </p>
          </div>
        </div>
        <DialogFooter>
          <Button onClick={() => setBusy(null)} disabled={closing} autoFocus>{t("Keep working")}</Button>
          <Button variant="danger" onClick={close} disabled={closing}>
            {closing ? <Spinner size={14} className="text-white" /> : null} {jobs.length ? t("Stop jobs and close") : t("Close when finished")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
