import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import type { FolderKind, HealthStatus, ItemType, JobKind, JobStatus } from "./api";
import { locale, t, tc } from "./i18n";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function humanBytes(n: number | null | undefined): string {
  if (n == null) return "";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  if (i === 0) return `${n} ${t("bytes")}`;
  return `${v.toLocaleString(locale(), { minimumFractionDigits: v < 10 ? 2 : 1, maximumFractionDigits: v < 10 ? 2 : 1 })} ${units[i]}`;
}

export function formatDate(ms: number | null | undefined, opts: "short" | "long" = "short"): string {
  if (ms == null) return "";
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  if (opts === "long") {
    return d.toLocaleString(locale(), { dateStyle: "full", timeStyle: "short" });
  }
  const now = new Date();
  const sameDay = d.toDateString() === now.toDateString();
  if (sameDay) return d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  const sameYear = d.getFullYear() === now.getFullYear();
  return d.toLocaleDateString(locale(), sameYear ? { month: "short", day: "numeric" } : { year: "numeric", month: "short", day: "numeric" });
}

export function formatDuration(ms: number): string {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${(ms / 1000).toFixed(1)} s`;
  if (s < 3600) return `${Math.floor(s / 60)} min ${s % 60} s`;
  return `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`;
}

export function fileName(path: string): string {
  const i = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return i >= 0 ? path.slice(i + 1) : path;
}

export function dirName(path: string): string {
  const i = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return i >= 0 ? path.slice(0, i) : "";
}

export function hex(n: number): string {
  return "0x" + n.toString(16).toUpperCase();
}

/// A label table whose values are translated each time one is read, so the tables can
/// stay module constants and still follow the interface language.
function translated<T extends Record<string, string>>(table: T, context?: string): T {
  return new Proxy(table, {
    get: (o, k) => {
      if (typeof k !== "string" || !(k in o)) return Reflect.get(o, k);
      const v = o[k as keyof T] as string;
      return context ? tc(context, v) : t(v);
    },
  });
}

export const healthLabel: Record<HealthStatus, string> = translated({
  healthy: "Healthy",
  damaged: "Damaged",
  recovered: "Recovered",
  critical: "Critical",
});

export const healthTone: Record<HealthStatus, "success" | "warning" | "danger" | "neutral"> = {
  healthy: "success",
  damaged: "warning",
  recovered: "warning",
  critical: "danger",
};

export const jobStatusLabel: Record<JobStatus, string> = translated({
  queued: "Queued",
  running: "Running",
  completed: "Completed",
  completedWithWarnings: "Completed with warnings",
  failed: "Failed",
  cancelled: "Cancelled",
});

export const jobKindLabel: Record<JobKind, string> = translated({
  convert: "Convert",
  repair: "Repair",
  export: "Export",
  verify: "Verify",
  extractAttachments: "Extract attachments",
}, "job");

export const itemTypeLabel: Record<ItemType, string> = translated({
  mail: "Mail",
  appointment: "Appointment",
  contact: "Contact",
  distributionList: "Distribution list",
  task: "Task",
  note: "Note",
  journal: "Journal",
  meetingRequest: "Meeting",
  report: "Report",
  other: "Other",
});

export const folderKindOrder: FolderKind[] = [
  "inbox", "drafts", "sentItems", "outbox", "deletedItems", "junkEmail", "archive",
  "calendar", "contacts", "tasks", "notes", "journal", "search", "other", "root",
];

export function pluralize(n: number, word: string, plural = word + "s") {
  return `${n.toLocaleString(locale())} ${t(n === 1 ? word : plural)}`;
}
