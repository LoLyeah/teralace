import { useState, useEffect, useCallback, useRef, useMemo } from "react";
import { listen } from "@tauri-apps/api/event";
import { load } from "@tauri-apps/plugin-store";
import type { DownloadInfo, DownloadParams, TeraboxFileInfo } from "../lib/types";
import {
  getDownloadLink,
  addDownload,
  getAllDownloads,
  cancelDownload,
  pauseDownload,
  resumeDownload,
  clearFinishedDownloads,
} from "../lib/api";
import {
  notifyDownloadStarted,
  notifyDownloadComplete,
  notifyDownloadError,
} from "../lib/notifications";
import { extractFileSubpath } from "../lib/utils";
import { DEFAULT_MAX_CONCURRENT } from "../lib/settings";
import {
  type QueueItem,
  type QueueStatus,
  type PersistedQueueItem,
  buildPersistenceSignature,
  hydrateQueueItems,
  isForbiddenError,
  isRetriableDownloadError,
  toPersistedQueueItems,
} from "../lib/queue-helpers";

export type { QueueItem, QueueStatus };

const QUEUE_STORAGE_KEY = "teralace_persisted_queue";
const STORE_FILE = "queue.json";

let tauriStorePromise: Promise<any> | null = null;
function getTauriStore() {
  if (!tauriStorePromise) {
    tauriStorePromise = load(STORE_FILE);
  }
  return tauriStorePromise;
}

async function syncToTauriStore(items: PersistedQueueItem[]): Promise<void> {
  try {
    const s = await getTauriStore();
    await s.set("queue", items);
    await s.save();
  } catch {
    // Non-critical background sync
  }
}

function persistQueueToStorage(queue: QueueItem[]) {
  try {
    const itemsToSave = toPersistedQueueItems(queue);
    if (itemsToSave.length > 0) {
      localStorage.setItem(QUEUE_STORAGE_KEY, JSON.stringify(itemsToSave));
    } else {
      localStorage.removeItem(QUEUE_STORAGE_KEY);
    }
    syncToTauriStore(itemsToSave).catch(() => {});
  } catch (e) {
    console.error("Failed to persist download queue:", e);
  }
}

function loadInitialQueue(): QueueItem[] {
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(QUEUE_STORAGE_KEY) : null;
    if (!raw) return [];
    const hydrated = hydrateQueueItems(JSON.parse(raw));
    if (hydrated.length > 0) {
      console.log(`[Queue] Restoring ${hydrated.length} item(s) from persistent queue`);
    }
    return hydrated;
  } catch (e) {
    console.warn("Failed to load initial queue from localStorage:", e);
    return [];
  }
}

export function useDownloadQueue() {
  const initialQueueRef = useRef<QueueItem[] | null>(null);
  if (initialQueueRef.current === null) {
    initialQueueRef.current = loadInitialQueue();
  }

  const [queue, setQueue] = useState<QueueItem[]>(initialQueueRef.current);
  const [isProcessing, setIsProcessing] = useState<boolean>(() =>
    (initialQueueRef.current || []).some((i) => i.status === "pending")
  );
  const [maxConcurrent, setMaxConcurrent] = useState(DEFAULT_MAX_CONCURRENT);

  const queueRef = useRef(queue);
  queueRef.current = queue;

  const notifiedStartedRef = useRef<Set<string>>(new Set());
  const notifiedCompleteRef = useRef<Set<string>>(new Set());
  const notifiedErrorRef = useRef<Set<string>>(new Set());
  const retryingRef = useRef<Set<string>>(new Set());
  // Prevent overwriting Tauri store backup with [] before fallback restore completes
  const hydratedRef = useRef<boolean>((initialQueueRef.current || []).length > 0);

  // Persist queue ONLY when structural/status signature changes (not every byte tick!)
  const persistenceSignature = useMemo(() => buildPersistenceSignature(queue), [queue]);
  useEffect(() => {
    if (!hydratedRef.current) return;
    persistQueueToStorage(queueRef.current);
  }, [persistenceSignature]);

  // Flush final byte progress cleanly on unload
  useEffect(() => {
    const handleUnload = () => {
      if (hydratedRef.current) persistQueueToStorage(queueRef.current);
    };
    window.addEventListener("beforeunload", handleUnload);
    window.addEventListener("pagehide", handleUnload);
    return () => {
      window.removeEventListener("beforeunload", handleUnload);
      window.removeEventListener("pagehide", handleUnload);
    };
  }, []);

  // Fallback check from Tauri store if localStorage was empty
  useEffect(() => {
    if (hydratedRef.current) return;
    getTauriStore()
      .then(async (s) => {
        try {
          const items = await s.get("queue");
          const restored = hydrateQueueItems(items);
          if (restored.length > 0 && queueRef.current.length === 0) {
            console.log(`[Queue] Restoring ${restored.length} item(s) from Tauri store backup`);
            setQueue(restored);
            if (restored.some((i) => i.status === "pending")) {
              setIsProcessing(true);
            }
          }
        } catch {}
      })
      .catch(() => {})
      .finally(() => {
        hydratedRef.current = true;
      });
  }, []);

  const updateItem = useCallback((id: string, updates: Partial<QueueItem>) => {
    setQueue((prev) =>
      prev.map((item) => (item.id === id ? { ...item, ...updates } : item))
    );
  }, []);

  const handleStatusBatch = useCallback(
    (updates: DownloadInfo[]) => {
      if (!updates || updates.length === 0) return;

      const byGid = new Map<string, DownloadInfo>();
      for (const info of updates) {
        byGid.set(info.gid, info);
      }

      const refetchCandidates: Array<{ item: QueueItem; status: DownloadInfo }> = [];

      setQueue((prev) => {
        let changed = false;
        const next = prev.map((item) => {
          if (!item.gid) return item;
          const info = byGid.get(item.gid);
          if (!info) return item;
          if (item.status === "completed" || item.status === "cancelled") return item;

          if (info.status === "complete") {
            changed = true;
            if (!notifiedCompleteRef.current.has(item.id)) {
              notifiedCompleteRef.current.add(item.id);
              notifyDownloadComplete(item.file.name);
            }
            return {
              ...item,
              status: "completed" as QueueStatus,
              progress: 100,
              speed: 0,
              downloaded: info.total_size || info.downloaded,
              total: info.total_size || item.total,
              filePath: info.file_path || item.filePath,
              error: undefined,
            };
          }

          if (info.status === "paused") {
            if (
              item.status === "paused" &&
              item.downloaded === info.downloaded &&
              item.speed === 0
            ) {
              return item;
            }
            changed = true;
            return {
              ...item,
              status: "paused" as QueueStatus,
              progress: info.progress,
              speed: 0,
              downloaded: info.downloaded,
              total: info.total_size || item.total,
              filePath: info.file_path || item.filePath,
            };
          }

          if (info.status === "error" || info.status === "removed") {
            const { is403, shouldRefetch } = isRetriableDownloadError(info.error_message);
            const retries = item.linkRetries || 0;

            if (
              info.status === "error" &&
              shouldRefetch &&
              retries < 1 &&
              !retryingRef.current.has(item.id)
            ) {
              retryingRef.current.add(item.id);
              refetchCandidates.push({ item, status: info });
              changed = true;
              return {
                ...item,
                status: "fetching_link" as QueueStatus,
                linkRetries: retries + 1,
                error: is403
                  ? "Link expired (HTTP 403). Auto-refetching fresh link..."
                  : "CDN connection dropped. Auto-refetching fresh link...",
                speed: 0,
                gid: undefined,
              };
            }

            if (retryingRef.current.has(item.id)) {
              return item;
            }

            const errMsg =
              info.error_message ||
              (info.status === "removed" ? "Cancelled" : "Download failed");
            changed = true;
            if (info.status === "error" && !notifiedErrorRef.current.has(item.id)) {
              notifiedErrorRef.current.add(item.id);
              notifyDownloadError(item.file.name, errMsg);
            }
            return {
              ...item,
              status: (info.status === "error" ? "error" : "cancelled") as QueueStatus,
              error: errMsg,
              speed: 0,
            };
          }

          // Active / waiting progress tick
          if (
            item.status === "downloading" &&
            item.downloaded === info.downloaded &&
            item.total === info.total_size &&
            item.speed === info.speed &&
            item.filePath === (info.file_path || item.filePath)
          ) {
            return item;
          }

          changed = true;
          return {
            ...item,
            status: "downloading" as QueueStatus,
            progress: info.progress,
            speed: info.speed,
            downloaded: info.downloaded,
            total: info.total_size || item.total,
            filePath: info.file_path || item.filePath,
          };
        });
        return changed ? next : prev;
      });

      // Execute auto-refetches outside the state updater
      for (const { item, status } of refetchCandidates) {
        console.log(
          `[Queue] Retriable error detected for ${item.file.name} (${status.error_message}). Auto-refetching fresh download link (1/1)...`
        );
        const cleanParams = { ...item.params, direct_link: undefined };
        getDownloadLink(cleanParams)
          .then(async (linkResult) => {
            if (!linkResult.ok || !linkResult.download_link) {
              throw new Error(linkResult.error_message || "Failed to auto-refetch download link");
            }
            const newGid = await addDownload(
              linkResult.download_link,
              item.downloadDir,
              item.file.name,
              item.subpath,
              item.id
            );
            updateItem(item.id, {
              gid: newGid,
              status: "downloading",
              error: undefined,
              params: { ...cleanParams, direct_link: linkResult.download_link },
            });
          })
          .catch((refetchErr) => {
            const errText =
              refetchErr instanceof Error
                ? refetchErr.message
                : "Failed to auto-refetch download link";
            updateItem(item.id, {
              status: "error",
              error: errText,
              speed: 0,
            });
            if (!notifiedErrorRef.current.has(item.id)) {
              notifiedErrorRef.current.add(item.id);
              notifyDownloadError(item.file.name, errText);
            }
          })
          .finally(() => {
            retryingRef.current.delete(item.id);
          });
      }
    },
    [updateItem]
  );

  // Subscribe to Rust batched progress events (replaces 1s per-item IPC polling)
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<DownloadInfo[]>("downloads-progress", (event) => {
      if (Array.isArray(event.payload)) {
        handleStatusBatch(event.payload);
      }
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch((e) => {
        console.warn("[Queue] Failed to subscribe to downloads-progress event:", e);
      });

    // Initial one-shot sync for any backend tasks already running
    getAllDownloads()
      .then((all) => {
        if (Array.isArray(all) && all.length > 0) {
          handleStatusBatch(all);
        }
      })
      .catch(() => {});

    return () => {
      if (unlisten) unlisten();
    };
  }, [handleStatusBatch]);

  const addToQueue = useCallback(
    (
      files: TeraboxFileInfo[],
      params: Omit<DownloadParams, "fs_id">,
      downloadDir?: string,
      preserveHierarchy: boolean = true
    ) => {
      setQueue((prev) => {
        const newItems = files
          .filter((f) => !prev.some((p) => p.id === f.fs_id))
          .map((file) => {
            const subpath = preserveHierarchy ? extractFileSubpath(file) : undefined;
            return {
              id: file.fs_id,
              file,
              status: "pending" as QueueStatus,
              progress: 0,
              speed: 0,
              downloaded: 0,
              total: file.size || 0,
              params: {
                ...params,
                fs_id: file.fs_id,
                direct_link: file.direct_link,
                path: file.path,
              },
              downloadDir,
              subpath: subpath || undefined,
              linkRetries: 0,
            };
          });
        return [...prev, ...newItems];
      });
    },
    []
  );

  const removeFromQueue = useCallback(async (id: string) => {
    const item = queueRef.current.find((i) => i.id === id);
    if (!item) return;

    notifiedStartedRef.current.delete(id);
    notifiedCompleteRef.current.delete(id);
    notifiedErrorRef.current.delete(id);
    retryingRef.current.delete(id);

    if (item.gid && (item.status === "downloading" || item.status === "paused")) {
      try {
        await cancelDownload(item.gid);
      } catch (e) {
        console.error("Failed to cancel download:", e);
      }
    }

    setQueue((prev) => prev.filter((i) => i.id !== id));
    clearFinishedDownloads().catch(() => {});
  }, []);

  const pauseItem = useCallback(
    async (id: string) => {
      const item = queueRef.current.find((i) => i.id === id);
      if (!item) return;
      if (item.status === "downloading" && item.gid) {
        try {
          await pauseDownload(item.gid);
          updateItem(id, { status: "paused", speed: 0 });
        } catch (e) {
          console.error("Failed to pause download:", e);
        }
      } else if (item.status === "pending") {
        updateItem(id, { status: "paused", speed: 0 });
      }
    },
    [updateItem]
  );

  const resumeItem = useCallback(
    async (id: string) => {
      const item = queueRef.current.find((i) => i.id === id);
      if (!item || item.status !== "paused") return;

      if (item.gid) {
        try {
          await resumeDownload(item.gid);
          updateItem(id, { status: "downloading", error: undefined });
          return;
        } catch (e) {
          console.warn(
            `[Queue] Backend task ${item.gid} unavailable for direct resume; re-queuing with disk resume key.`
          );
        }
      }

      // Re-queue so a fresh link is fetched and on-disk `.partN` files resume automatically
      updateItem(id, {
        status: "pending",
        gid: undefined,
        speed: 0,
        error: undefined,
        params: { ...item.params, direct_link: undefined },
      });
      setIsProcessing(true);
    },
    [updateItem]
  );

  const startItem = useCallback(
    async (id: string) => {
      const item = queueRef.current.find((i) => i.id === id);
      if (!item || item.status !== "pending") return;

      updateItem(id, { status: "fetching_link", error: undefined });

      try {
        let linkResult = await getDownloadLink(item.params);

        // Auto-refetch on 403 during initial link request if pre-filled direct_link was expired
        if (
          (!linkResult.ok || !linkResult.download_link) &&
          item.params.direct_link &&
          isForbiddenError(linkResult.error_message) &&
          (item.linkRetries || 0) < 1
        ) {
          console.log(
            `[Queue] 403 on getDownloadLink for ${item.file.name}, auto-refetching with clean params...`
          );
          const cleanParams = { ...item.params, direct_link: undefined };
          updateItem(id, { linkRetries: 1, params: cleanParams });
          linkResult = await getDownloadLink(cleanParams);
        }

        if (!linkResult.ok || !linkResult.download_link) {
          throw new Error(linkResult.error_message || "Failed to get download link");
        }

        const gid = await addDownload(
          linkResult.download_link,
          item.downloadDir,
          item.file.name,
          item.subpath,
          item.id
        );

        updateItem(id, { status: "downloading", gid });

        if (!notifiedStartedRef.current.has(id)) {
          notifiedStartedRef.current.add(id);
          notifyDownloadStarted(item.file.name);
        }
      } catch (err) {
        const errMessage = err instanceof Error ? err.message : "Unknown error";
        updateItem(id, {
          status: "error",
          error: errMessage,
          speed: 0,
        });

        if (!notifiedErrorRef.current.has(id)) {
          notifiedErrorRef.current.add(id);
          notifyDownloadError(item.file.name, errMessage);
        }
      }
    },
    [updateItem]
  );

  const retryItem = useCallback((id: string) => {
    notifiedStartedRef.current.delete(id);
    notifiedCompleteRef.current.delete(id);
    notifiedErrorRef.current.delete(id);
    retryingRef.current.delete(id);

    setQueue((prev) =>
      prev.map((item) => {
        if (item.id === id) {
          return {
            ...item,
            status: "pending" as QueueStatus,
            error: undefined,
            speed: 0,
            gid: undefined,
            linkRetries: 0,
            params: { ...item.params, direct_link: undefined },
          };
        }
        return item;
      })
    );
    setIsProcessing(true);
  }, []);

  // Queue Processor
  useEffect(() => {
    if (!isProcessing) return;

    const activeCount = queue.filter(
      (i) => i.status === "downloading" || i.status === "fetching_link"
    ).length;
    const pendingCount = queue.filter((i) => i.status === "pending").length;

    if (activeCount === 0 && pendingCount === 0) {
      setIsProcessing(false);
      return;
    }

    if (activeCount < maxConcurrent) {
      const nextItem = queue.find((i) => i.status === "pending");
      if (nextItem) {
        startItem(nextItem.id);
      }
    }
  }, [queue, isProcessing, maxConcurrent, startItem]);

  const clearCompleted = useCallback(() => {
    setQueue((q) => q.filter((i) => i.status !== "completed"));
    clearFinishedDownloads().catch(() => {});
  }, []);

  const clearAll = useCallback(() => {
    setQueue((q) =>
      q.filter(
        (i) =>
          i.status === "downloading" ||
          i.status === "fetching_link" ||
          i.status === "paused"
      )
    );
    clearFinishedDownloads().catch(() => {});
  }, []);

  const startQueue = useCallback(() => {
    const pausedItems = queueRef.current.filter((i) => i.status === "paused");
    for (const item of pausedItems) {
      void resumeItem(item.id);
    }
    setIsProcessing(true);
  }, [resumeItem]);

  const pauseQueue = useCallback(() => {
    setIsProcessing(false);
    const activeItems = queueRef.current.filter((i) => i.status === "downloading");
    for (const item of activeItems) {
      void pauseItem(item.id);
    }
  }, [pauseItem]);

  return {
    queue,
    addToQueue,
    startQueue,
    pauseQueue,
    pauseItem,
    resumeItem,
    removeFromQueue,
    retryItem,
    isProcessing,
    clearCompleted,
    clearAll,
    setMaxConcurrent,
    maxConcurrent,
  };
}
