import { save } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, CheckCircle2, FileJson, Info } from "lucide-react";
import { api, errorMessage, type OpenedMailbox } from "@/lib/api";
import { useApp } from "@/lib/store";
import { healthLabel, healthTone, hex, humanBytes } from "@/lib/utils";
import { Badge, Button, Dialog, DialogContent } from "@/components/ui";
import { t } from "@/lib/i18n";

export function FileHealthDialog({ open, onOpenChange, mailbox }: { open: boolean; onOpenChange: (o: boolean) => void; mailbox: OpenedMailbox }) {
  const info = mailbox.info;
  const toast = useApp((s) => s.toast);
  const openMailbox = useApp((s) => s.openMailbox);
  const setPage = useApp((s) => s.setPage);
  const setPendingSource = useApp((s) => s.setPendingSource);

  const exportJson = async () => {
    const path = await save({ defaultPath: info.fileName.replace(/\.[^.]+$/, "") + "-structure.json", filters: [{ name: "JSON", extensions: ["json"] }] });
    if (!path) return;
    try {
      await api.exportStructureJson(mailbox.id, path);
      toast({ tone: "success", title: t("Structure exported"), detail: path });
    } catch (e) {
      toast({ tone: "danger", title: t("Export failed"), detail: errorMessage(e) });
    }
  };

  const rows: [string, React.ReactNode][] = [
    [t("Path"), <span className="selectable break-all">{info.path}</span>],
    [t("Type"), info.isOst ? t("OST (Outlook offline store)") : t("PST (personal folders)")],
    [t("Layout"), info.format === "ansi" ? t("ANSI, Outlook 97 to 2002, 32-bit ids") : info.format === "unicode4k" ? t("Unicode, 4K pages, compressed blocks (Outlook 2013 and later OST)") : t("Unicode, 512-byte pages")],
    [t("Format version"), String(info.formatVersion)],
    [t("Block encoding"), info.encoding],
    [t("Size"), t("{disk} on disk, {declared} declared in the header", { disk: humanBytes(info.sizeBytes), declared: humanBytes(info.declaredBytes) })],
    [t("Allocation maps"), info.amapValid ? t("marked valid") : t("marked invalid (the file was not closed cleanly)")],
    [t("Index"), info.indexSource === "header" ? t("read from the header's B-trees") : t("recovered by sweeping the file")],
    [t("Contents"), t("{folders} folders, {messages} messages, {nodes} nodes, {blocks} blocks", { folders: info.folderCount.toLocaleString(), messages: info.messageCount.toLocaleString(), nodes: info.nodeCount.toLocaleString(), blocks: info.blockCount.toLocaleString() })],
  ];

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title={info.fileName} description={t("What the file is, and what is wrong with it")} wide>
        <div className="flex items-center gap-2">
          <Badge tone={healthTone[info.health]}>{healthLabel[info.health]}</Badge>
          <span className="text-xs text-fg-muted">
            {info.health === "healthy" && t("Header, index and every structure read so far check out.")}
            {info.health === "damaged" && t("The file opened from its own index, but problems were found along the way.")}
            {info.health === "recovered" && t("The header's index was unusable. Contents were recovered by sweeping surviving pages and carving blocks.")}
            {info.health === "critical" && t("Essential structures are missing. Export is the way to get the mail out.")}
          </span>
        </div>
        <table className="mt-3 w-full text-xs">
          <tbody className="divide-y divide-border">
            {rows.map(([k, v]) => (
              <tr key={k}>
                <th className="w-36 py-1.5 pr-3 text-left align-top font-medium text-fg-muted">{k}</th>
                <td className="py-1.5">{v}</td>
              </tr>
            ))}
          </tbody>
        </table>

        {info.essentialsMissing.length > 0 && (
          <div className="mt-3 flex items-start gap-2 rounded-md border border-danger/40 bg-danger-soft p-3 text-xs text-danger">
            <AlertTriangle size={14} className="mt-0.5 shrink-0" />
            <div>{t("Missing: {list}. A PST written from this file will not open in Outlook.", { list: info.essentialsMissing.join(", ") })}</div>
          </div>
        )}

        {info.recovery && (
          <div className="mt-3 rounded-md border border-border bg-surface-2 p-3 text-xs">
            <div className="mb-1 font-semibold">{t("Recovery")}</div>
            <div className="text-fg-muted">
              {t("{pages} pages swept: {nbt} node pages and {bbt} block pages survived, {damaged} failed their checksum.", { pages: info.recovery.pagesScanned.toLocaleString(), nbt: info.recovery.nbtPages, bbt: info.recovery.bbtPages, damaged: info.recovery.damagedPages })}
              {info.recovery.carvedBlocks > 0 && " " + t("{n} blocks carved out of the file with no index at all.", { n: info.recovery.carvedBlocks.toLocaleString() })}
              {" "}{t("{nodes} nodes recovered; {superseded} superseded entries ignored, {unresolved} unresolved.", { nodes: info.recovery.sweptNodes.toLocaleString(), superseded: info.recovery.superseded, unresolved: info.recovery.unresolved })}
            </div>
            {info.recovery.stale.length > 0 && (
              <div className="mt-2">
                <div className="font-medium text-warning">{t("{n} node(s) recovered at a revision that cannot be confirmed", { n: info.recovery.stale.length })}</div>
                <ul className="mt-1 max-h-32 overflow-auto font-mono text-[11px] text-fg-muted">
                  {info.recovery.stale.slice(0, 50).map((s) => (
                    <li key={s.nid}>
                      {hex(s.nid)}: {t("{n} revision(s)", { n: s.versions })}{s.dangling ? t(", data block missing") : ""}
                    </li>
                  ))}
                </ul>
                <p className="mt-1 text-fg-subtle">{t("These read normally but may be an older copy. Nothing in the file says which.")}</p>
              </div>
            )}
          </div>
        )}

        <div className="mt-3">
          <div className="mb-1 flex items-center gap-1.5 text-xs font-semibold">
            {info.warnings.length === 0 ? <CheckCircle2 size={14} className="text-success" /> : <AlertTriangle size={14} className="text-warning" />}
            {info.warnings.length === 0 ? t("No structural damage found") : t("{n} problem(s) found", { n: info.problemCount }) + (info.problemCount > info.warnings.length ? t(", {n} listed", { n: info.warnings.length }) : "")}
          </div>
          {info.warnings.length > 0 && (
            <ul className="max-h-48 overflow-auto rounded-md border border-border bg-surface-2 p-2 text-[11px] selectable">
              {info.warnings.map((w, i) => (
                <li key={i} className="py-0.5">{w}</li>
              ))}
            </ul>
          )}
        </div>

        <div className="mt-3 rounded-md border border-border p-3 text-xs">
          <div className="mb-1 font-semibold">{t("Node types")}</div>
          <div className="grid grid-cols-2 gap-x-4 gap-y-0.5 font-mono text-[11px] text-fg-muted md:grid-cols-3">
            {info.nodeTypes.map((nt) => (
              <div key={nt.nidType} className="flex justify-between gap-2">
                <span className="truncate">0x{nt.nidType.toString(16).padStart(2, "0")} {nt.name}</span>
                <span>{nt.count.toLocaleString()}</span>
              </div>
            ))}
          </div>
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button size="sm" onClick={exportJson}><FileJson size={13} /> {t("Export structure as JSON")}</Button>
          <Button
            size="sm"
            onClick={() => {
              setPendingSource(info.path);
              setPage("repair");
              onOpenChange(false);
            }}
          >
            <Info size={13} /> {t("Verify or repair")}
          </Button>
          {info.indexSource === "header" && (
            <Button
              size="sm"
              variant="ghost"
              onClick={async () => {
                onOpenChange(false);
                try {
                  await openMailbox(info.path, true);
                  toast({ tone: "info", title: t("Reopened in salvage mode"), detail: t("The header's index was ignored and rebuilt by sweeping. Deleted items whose entries survived may now appear.") });
                } catch (e) {
                  toast({ tone: "danger", title: t("Salvage open failed"), detail: errorMessage(e) });
                }
              }}
            >
              {t("Reopen in salvage mode")}
            </Button>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
