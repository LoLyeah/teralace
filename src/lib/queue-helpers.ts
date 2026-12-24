import type { DownloadParams, TeraboxFileInfo } from "./types";

export type QueueStatus =
  | "pending"
  | "fetching_link"
  | "downloading"
  | "paused"
  | "completed"
  | "error"
  | "cancelled";

export interface QueueItem {
  id: string;
  file: TeraboxFileInfo;
  status: QueueStatus;
  gid?: string;
  progress: number;
  speed: number;
  downloaded: number;
  total: number;
  error?: string;
  params: DownloadParams;
  downloadDir?: string;
  subpath?: string;
  filePath?: string;
  linkRetries?: number;
}

export interface PersistedQueueItem {
  id: string;
  file: TeraboxFileInfo;
  params: DownloadParams;
  downloadDir?: string;
  subpath?: string;
  filePath?: string;
  total: number;
  downloaded: number;
  progress: number;
  status?: "pending" | "paused";
}

/**
 * Checks whether an error message indicates HTTP 403 / expired link or a transient transport failure
 * that may succeed with a freshly resolved CDN link.
 */
export function isRetriableDownloadError(errorMessage?: string | null): {
  is403: boolean;
  shouldRefetch: boolean;
} {
  if (!errorMessage) return { is403: false, shouldRefetch: false };
  const msg = errorMessage.toLowerCase();
  const is403 =
    msg.includes("403") ||
    msg.includes("forbidden") ||
    msg.includes("access denied") ||
    msg.includes("user not exists") ||
    msg.includes("31045");
  const isTransient =
    msg.includes("range request failed") ||
    msg.includes("request failed") ||
    msg.includes("read error") ||
    msg.includes("chunk error") ||
    msg.includes("timed out");
  return { is403, shouldRefetch: is403 || isTransient };
}

export function isForbiddenError(errorMessage?: string | null): boolean {
  return isRetriableDownloadError(errorMessage).is403;
}

/**
 * Filters queue items that should survive app restarts, clearing stale `direct_link` URLs
 * so fresh CDN links are fetched upon resume.
 */
export function toPersistedQueueItems(queue: QueueItem[]): PersistedQueueItem[] {
  return queue
    .filter(
      (item) =>
        item.status === "pending" ||
        item.status === "downloading" ||
        item.status === "fetching_link" ||
        item.status === "paused"
    )
    .map((item) => ({
      id: item.id,
      file: item.file,
      params: { ...item.params, direct_link: undefined },
      downloadDir: item.downloadDir,
      subpath: item.subpath,
      filePath: item.filePath,
      total: item.total || item.file?.size || 0,
      downloaded: item.downloaded || 0,
      progress: item.progress || 0,
      status: item.status === "paused" ? "paused" : "pending",
    }));
}

/**
 * Builds a lightweight structural signature that ignores per-tick byte/speed fluctuations,
 * avoiding disk writes every 500ms-1s during active downloads.
 */
export function buildPersistenceSignature(queue: QueueItem[]): string {
  return queue
    .filter(
      (item) =>
        item.status === "pending" ||
        item.status === "downloading" ||
        item.status === "fetching_link" ||
        item.status === "paused"
    )
    .map((item) =>
      [
        item.id,
        item.status === "paused" ? "paused" : "active",
        item.downloadDir || "",
        item.subpath || "",
        item.filePath || "",
        item.total || item.file?.size || 0,
      ].join(":")
    )
    .join("|");
}

export function hydrateQueueItems(parsed: unknown): QueueItem[] {
  if (!Array.isArray(parsed) || parsed.length === 0) return [];
  return parsed.map((item: PersistedQueueItem) => ({
    id: item.id,
    file: item.file,
    status: item.status === "paused" ? ("paused" as QueueStatus) : ("pending" as QueueStatus),
    progress: item.progress || 0,
    speed: 0,
    downloaded: item.downloaded || 0,
    total: item.total || item.file?.size || 0,
    params: { ...item.params, direct_link: undefined },
    downloadDir: item.downloadDir,
    subpath: item.subpath,
    filePath: item.filePath,
    linkRetries: 0,
  }));
}

/**
 * Extracts the parent directory from a POSIX or Windows file path.
 * Returns `undefined` when no parent separator is present.
 */
export function getParentDirectory(filePath?: string | null): string | undefined {
  if (!filePath) return undefined;
  const lastSep = Math.max(filePath.lastIndexOf("/"), filePath.lastIndexOf("\\"));
  if (lastSep <= 0) return undefined;
  return filePath.substring(0, lastSep);
}
