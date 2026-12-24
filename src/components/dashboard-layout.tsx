import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { exit } from "@tauri-apps/plugin-process";
import {
  AlertCircle,
  AlertTriangle,
  Clipboard,
  FileDown,
  FolderOpen,
  Layers,
  Link,
  Loader2,
  Power,
  Settings,
  X,
  Zap,
} from "lucide-react";
import { Button } from "./ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "./ui/card";
import { Input } from "./ui/input";
import { FileList, SelectAllButton } from "./file-list";
import { ThemeToggle } from "./theme-toggle";
import { QueuePanel } from "./queue-panel";
import { SettingsModal, type SettingsTab } from "./settings-modal";
import { MediaPreviewModal } from "./media-preview-modal";
import {
  DeleteConfirmModal,
  type DeleteConfirmationState,
} from "./delete-confirm-modal";
import {
  checkForUpdates,
  deleteFileFromDisk,
  exitApp,
  formatBytes,
  formatSpeed,
  getBandwidthLimit,
  getEndpointStats,
  getFolderContents,
  getFolderFilesRecursive,
  getTeraboxInfo,
  openDownloadDir,
  openFile,
  openTeraboxLogin,
  pingEndpointHealth,
  saveApiEndpoints,
  saveTeraboxCookie,
  setBandwidthLimit,
} from "../lib/api";
import {
  checkNotificationPermission,
  clearDownloadNotification,
  ensureNotificationPermission,
  requestAppNotificationPermission,
  updateDownloadNotification,
} from "../lib/notifications";
import { readClipboardText } from "../lib/clipboard";
import { DEFAULT_ENDPOINTS, loadSettings, saveSettings } from "../lib/settings";
import type {
  ApiEndpointConfig,
  EndpointHealthInfo,
  TeraboxFileInfo,
  TeraboxInfo,
  UpdateCheckResult,
} from "../lib/types";
import { type QueueItem, useDownloadQueue } from "../hooks/use-download-queue";
import { getParentDirectory } from "../lib/queue-helpers";
import { cn, isAndroid } from "../lib/utils";

declare const __APP_VERSION__: string;
const defaultAppVersion = typeof __APP_VERSION__ !== "undefined" ? __APP_VERSION__ : "1.2.9";

const SUPPORTED_MIRRORS = [
  "terabox.app",
  "1024terabox.com",
  "terasharelink.com",
  "4funbox.com",
  "mirrobox.com",
];

export function DashboardLayout() {
  const [currentAppVersion, setCurrentAppVersion] = useState(defaultAppVersion);
  const [hasNotifPermission, setHasNotifPermission] = useState<boolean | null>(null);
  const [dismissedNotifBanner, setDismissedNotifBanner] = useState(false);

  const checkPermissions = useCallback(async () => {
    try {
      const granted = await checkNotificationPermission();
      setHasNotifPermission(granted);
      return granted;
    } catch {
      return false;
    }
  }, []);

  const handleEnableNotifications = useCallback(async () => {
    try {
      const granted = await requestAppNotificationPermission();
      setHasNotifPermission(granted);
      if (granted) setDismissedNotifBanner(false);
    } catch (e) {
      console.warn("Failed to request notification permission:", e);
    }
  }, []);

  useEffect(() => {
    import("@tauri-apps/api/app")
      .then((m) => m.getVersion())
      .then((v) => {
        if (v) setCurrentAppVersion(v);
      })
      .catch(() => {});

    checkPermissions();
    const notifTimer = setTimeout(() => {
      ensureNotificationPermission()
        .then((granted) => setHasNotifPermission(granted))
        .catch(() => setHasNotifPermission(false));
    }, 600);

    const handleFocus = () => checkPermissions();
    const handleVisibility = () => {
      if (document.visibilityState === "visible") checkPermissions();
    };
    window.addEventListener("focus", handleFocus);
    document.addEventListener("visibilitychange", handleVisibility);

    return () => {
      clearTimeout(notifTimer);
      window.removeEventListener("focus", handleFocus);
      document.removeEventListener("visibilitychange", handleVisibility);
    };
  }, [checkPermissions]);

  const [url, setUrl] = useState("");
  const [isFetching, setIsFetching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [teraboxInfo, setTeraboxInfo] = useState<TeraboxInfo | null>(null);
  const [selectedFiles, setSelectedFiles] = useState<Set<string>>(new Set());
  const [downloadDir, setDownloadDir] = useState("");
  const [preserveFolderStructure, setPreserveFolderStructure] = useState(true);
  const [downloadMode, setDownloadMode] = useState(2);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [mobileTab, setMobileTab] = useState<"source" | "queue">("source");
  const [maxOverallLimit, setMaxOverallLimit] = useState(0);
  const [maxDownloadLimit, setMaxDownloadLimit] = useState(0);

  const [previewMediaUrl, setPreviewMediaUrl] = useState<string | null>(null);
  const [previewMediaName, setPreviewMediaName] = useState<string | null>(null);

  const [apiEndpoints, setApiEndpoints] = useState<ApiEndpointConfig[]>(DEFAULT_ENDPOINTS);
  const [endpointStats, setEndpointStats] = useState<EndpointHealthInfo[]>([]);
  const [indexsubtitleApiKey, setIndexsubtitleApiKey] = useState("");
  const [teraboxCookie, setTeraboxCookie] = useState("");
  const [isLoggingIn, setIsLoggingIn] = useState(false);
  const [isPingingEndpoints, setIsPingingEndpoints] = useState(false);
  const [cookieCapturedSuccess, setCookieCapturedSuccess] = useState(false);

  const [currentPath, setCurrentPath] = useState("");
  const [folderCache, setFolderCache] = useState<Record<string, TeraboxFileInfo[]>>({});
  const [isLoadingFolder, setIsLoadingFolder] = useState(false);
  const [isQueuingFolder, setIsQueuingFolder] = useState<string | null>(null);

  const [isCheckingUpdate, setIsCheckingUpdate] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);

  const [deleteConfirmation, setDeleteConfirmation] = useState<DeleteConfirmationState | null>(null);
  const [deleteFromStorage, setDeleteFromStorage] = useState(true);
  const [isDeleting, setIsDeleting] = useState(false);
  const [hasDismissedGuestPrompt, setHasDismissedGuestPrompt] = useState(false);

  const {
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
  } = useDownloadQueue();

  const totalSpeed = useMemo(
    () =>
      queue
        .filter((item) => item.status === "downloading")
        .reduce((sum, item) => sum + (item.speed || 0), 0),
    [queue]
  );

  const activeDownloadingCount = useMemo(
    () => queue.filter((item) => item.status === "downloading").length,
    [queue]
  );

  const hasActiveOrPending = useMemo(
    () =>
      queue.some(
        (item) =>
          item.status === "downloading" ||
          item.status === "fetching_link" ||
          item.status === "pending" ||
          item.status === "paused"
      ),
    [queue]
  );

  const handleOpenFile = useCallback(async (item: QueueItem) => {
    try {
      const targetPath =
        item.filePath ||
        (item.downloadDir
          ? `${item.downloadDir}/${item.subpath ? `${item.subpath}/` : ""}${item.file.name}`
          : item.file.name);
      await openFile(targetPath);
    } catch (e) {
      console.error("Failed to open file, falling back to folder:", e);
      if (!isAndroid) {
        const folderToOpen =
          getParentDirectory(item.filePath) ||
          (item.downloadDir && item.subpath
            ? `${item.downloadDir}/${item.subpath}`
            : item.downloadDir || undefined);
        await openDownloadDir(folderToOpen).catch(() => {});
      }
    }
  }, []);

  const handleCheckForUpdates = useCallback(async () => {
    setIsCheckingUpdate(true);
    setUpdateError(null);
    setUpdateResult(null);
    try {
      setUpdateResult(await checkForUpdates());
    } catch (err) {
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      setIsCheckingUpdate(false);
    }
  }, []);

  const handleConfirmDelete = useCallback(async () => {
    if (!deleteConfirmation) return;
    setIsDeleting(true);
    try {
      if (deleteConfirmation.type === "single" && deleteConfirmation.item) {
        const item = deleteConfirmation.item;
        if (deleteFromStorage) {
          const targetPath =
            item.filePath ||
            (item.downloadDir
              ? `${item.downloadDir}/${item.subpath ? `${item.subpath}/` : ""}${item.file.name}`
              : undefined);
          if (targetPath) {
            await deleteFileFromDisk(targetPath).catch((err) =>
              console.error("Failed to delete file from disk:", err)
            );
          }
        }
        await removeFromQueue(item.id);
      } else if (deleteConfirmation.type === "completed") {
        if (deleteFromStorage) {
          for (const item of queue.filter((i) => i.status === "completed")) {
            const targetPath =
              item.filePath ||
              (item.downloadDir
                ? `${item.downloadDir}/${item.subpath ? `${item.subpath}/` : ""}${item.file.name}`
                : undefined);
            if (targetPath) {
              await deleteFileFromDisk(targetPath).catch((err) =>
                console.error("Failed to delete file from disk:", err)
              );
            }
          }
        }
        clearCompleted();
      } else if (deleteConfirmation.type === "all") {
        clearAll();
      }
    } finally {
      setIsDeleting(false);
      setDeleteConfirmation(null);
    }
  }, [deleteConfirmation, deleteFromStorage, queue, removeFromQueue, clearCompleted, clearAll]);

  const currentFiles = useMemo(() => {
    if (currentPath && folderCache[currentPath]) return folderCache[currentPath];
    return teraboxInfo?.list || [];
  }, [currentPath, folderCache, teraboxInfo]);

  const { selectedCount, selectedSize } = useMemo(() => {
    if (!teraboxInfo) return { selectedCount: 0, selectedSize: 0 };
    const allKnown = Object.values(folderCache).flat();
    const source = allKnown.length > 0 ? allKnown : teraboxInfo.list;
    const selected = source.filter(
      (f, idx, arr) =>
        selectedFiles.has(f.fs_id) && !f.is_dir && arr.findIndex((x) => x.fs_id === f.fs_id) === idx
    );
    return {
      selectedCount: selected.length,
      selectedSize: selected.reduce((acc, f) => acc + (f.size || 0), 0),
    };
  }, [teraboxInfo, selectedFiles, folderCache]);

  // Load settings from unified Rust store
  useEffect(() => {
    loadSettings().then(async (settings) => {
      setDownloadDir(settings.downloadDir);
      setDownloadMode(settings.downloadMode);
      setMaxConcurrent(settings.maxConcurrent);
      setPreserveFolderStructure(settings.preserveFolderStructure);
      setApiEndpoints(settings.apiEndpoints);
      setTeraboxCookie(settings.teraboxCookie);
      setIndexsubtitleApiKey(settings.indexsubtitleApiKey || "");
      try {
        const [overallLimit, downloadLimit] = await getBandwidthLimit();
        setMaxOverallLimit(overallLimit);
        setMaxDownloadLimit(downloadLimit);
      } catch {}
    });
  }, [setMaxConcurrent]);

  const refreshStats = useCallback(async () => {
    try {
      setEndpointStats(await getEndpointStats());
    } catch {}
  }, []);

  useEffect(() => {
    let unlistenCookie: (() => void) | undefined;
    let unlistenHealth: (() => void) | undefined;
    let unlistenLoginClosed: (() => void) | undefined;

    const handleCaptured = (cookie: string) => {
      if (!cookie) return;
      setTeraboxCookie(cookie);
      setCookieCapturedSuccess(true);
      setIsLoggingIn(false);
      saveTeraboxCookie(cookie).catch(() => {});
      setTimeout(() => setCookieCapturedSuccess(false), 6000);
    };

    if (typeof window !== "undefined") {
      (window as any).onTeraboxCookieCaptured = handleCaptured;
      (window as any).onTeraboxLoginDismissed = () => setIsLoggingIn(false);
    }

    listen<string>("terabox-cookie-captured", (event) => handleCaptured(event.payload))
      .then((fn) => (unlistenCookie = fn))
      .catch(() => {});
    listen<EndpointHealthInfo[]>("endpoint-health-updated", (event) => {
      if (event.payload) setEndpointStats(event.payload);
    })
      .then((fn) => (unlistenHealth = fn))
      .catch(() => {});
    listen("terabox-login-closed", () => setIsLoggingIn(false))
      .then((fn) => (unlistenLoginClosed = fn))
      .catch(() => {});

    return () => {
      unlistenCookie?.();
      unlistenHealth?.();
      unlistenLoginClosed?.();
      if (typeof window !== "undefined") {
        delete (window as any).onTeraboxCookieCaptured;
        delete (window as any).onTeraboxLoginDismissed;
      }
    };
  }, []);

  const pingEndpointsList = async (endpointsToProbe: ApiEndpointConfig[]) => {
    setIsPingingEndpoints(true);
    try {
      setEndpointStats(await pingEndpointHealth(endpointsToProbe));
    } catch (e) {
      console.error("Failed to ping endpoints:", e);
    } finally {
      setIsPingingEndpoints(false);
    }
  };

  const handleOpenLogin = async () => {
    setIsLoggingIn(true);
    if (
      typeof window !== "undefined" &&
      window.AndroidLogin &&
      typeof window.AndroidLogin.openLoginDialog === "function"
    ) {
      try {
        window.AndroidLogin.openLoginDialog();
      } catch {
        setIsLoggingIn(false);
      }
      return;
    }
    try {
      const res = await openTeraboxLogin();
      if (res === "opened_external") setIsLoggingIn(false);
    } catch {
      setIsLoggingIn(false);
    }
  };

  const handleCancelLogin = () => {
    setIsLoggingIn(false);
    if (
      typeof window !== "undefined" &&
      window.AndroidLogin &&
      typeof window.AndroidLogin.closeLoginDialog === "function"
    ) {
      try {
        window.AndroidLogin.closeLoginDialog();
      } catch {}
    }
  };

  useEffect(() => {
    refreshStats();
    const interval = setInterval(refreshStats, 10000);
    return () => clearInterval(interval);
  }, [refreshStats]);

  const handleCancelSettings = useCallback(() => {
    setShowSettings(false);
    loadSettings()
      .then((settings) => {
        setDownloadDir(settings.downloadDir);
        setDownloadMode(settings.downloadMode);
        setMaxConcurrent(settings.maxConcurrent);
        setPreserveFolderStructure(settings.preserveFolderStructure);
        setApiEndpoints(settings.apiEndpoints);
        setTeraboxCookie(settings.teraboxCookie);
        setIndexsubtitleApiKey(settings.indexsubtitleApiKey || "");
        setMaxOverallLimit(settings.maxOverallDownloadLimitKbPerSec);
        setMaxDownloadLimit(settings.maxDownloadLimitKbPerSec);
      })
      .catch(() => {});
    refreshStats();
  }, [refreshStats, setMaxConcurrent]);

  const handleSaveSettings = async () => {
    await saveSettings({
      downloadDir,
      downloadMode,
      maxConcurrent,
      maxOverallDownloadLimitKbPerSec: maxOverallLimit,
      maxDownloadLimitKbPerSec: maxDownloadLimit,
      apiEndpoints,
      teraboxCookie,
      preserveFolderStructure,
      indexsubtitleApiKey,
    });
    await setBandwidthLimit(maxOverallLimit, maxDownloadLimit).catch(() => {});
    await saveApiEndpoints(apiEndpoints).catch(() => {});
    setShowSettings(false);
  };

  const handleAddEndpoint = (name: string, epUrl: string, token: string) => {
    const newEp: ApiEndpointConfig = {
      id: `custom-${Date.now()}`,
      name,
      url: epUrl,
      token: token || null,
      enabled: true,
    };
    const updated = [...apiEndpoints, newEp];
    setApiEndpoints(updated);
    void pingEndpointsList(updated);
  };

  const handleToggleEndpoint = (id: string) => {
    const toggled = apiEndpoints.find((ep) => ep.id === id);
    const updated = apiEndpoints.map((ep) =>
      ep.id === id ? { ...ep, enabled: !ep.enabled } : ep
    );
    setApiEndpoints(updated);
    if (toggled && !toggled.enabled) void pingEndpointsList(updated);
  };

  const handleDeleteEndpoint = (id: string) => {
    setApiEndpoints((prev) => prev.filter((ep) => ep.id !== id));
  };

  useEffect(() => {
    const setupExitHandler = async () => {
      try {
        const appWindow = getCurrentWindow();
        return await appWindow.onCloseRequested(async (event) => {
          event.preventDefault();
          const yes = await confirm(
            "Are you sure you want to quit?\nActive downloads will be stopped.",
            { title: "Quit Teralace", kind: "warning", okLabel: "Quit", cancelLabel: "Cancel" }
          );
          if (yes) await exit(0);
        });
      } catch {
        return () => {};
      }
    };
    const unlistenPromise = setupExitHandler();
    return () => {
      unlistenPromise.then((unlisten) => unlisten && unlisten());
    };
  }, []);

  const handleQuitApp = useCallback(async () => {
    const yes = await confirm(
      "Are you sure you want to quit Teralace completely?\nActive downloads will be stopped and all background tasks terminated.",
      {
        title: "Quit Teralace",
        kind: "warning",
        okLabel: "Quit Completely",
        cancelLabel: "Cancel",
      }
    );
    if (yes) {
      await clearDownloadNotification().catch(() => {});
      try {
        await exitApp();
      } catch {
        await exit(0).catch(() => {});
      }
    }
  }, []);

  const prevActiveCountRef = useRef(0);
  useEffect(() => {
    if (activeDownloadingCount > 0) {
      const activeItems = queue.filter((item) => item.status === "downloading");
      const totalDownloaded = activeItems.reduce((acc, item) => acc + (item.downloaded || 0), 0);
      const totalBytes = activeItems.reduce((acc, item) => acc + (item.total || 0), 0);
      const progress = totalBytes > 0 ? (totalDownloaded / totalBytes) * 100 : 0;
      updateDownloadNotification(activeDownloadingCount, totalSpeed, progress);
    } else if (prevActiveCountRef.current > 0) {
      clearDownloadNotification();
    }
    prevActiveCountRef.current = activeDownloadingCount;
  }, [activeDownloadingCount, totalSpeed, queue]);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (previewMediaUrl) setPreviewMediaUrl(null);
        else if (showSettings) handleCancelSettings();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [previewMediaUrl, showSettings, handleCancelSettings]);

  const handleBrowse = async () => {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        defaultPath: downloadDir || undefined,
      });
      if (selected && typeof selected === "string") setDownloadDir(selected);
    } catch (err) {
      console.error("Failed to open dialog:", err);
    }
  };

  const handlePasteClipboard = async () => {
    try {
      const text = await readClipboardText();
      if (text && text.trim()) setUrl(text.trim());
      else document.getElementById("share-link-input")?.focus();
    } catch {}
  };

  const handleFetch = useCallback(async () => {
    if (!url.trim()) return;
    setIsFetching(true);
    setError(null);
    setTeraboxInfo(null);
    setSelectedFiles(new Set());
    setFolderCache({});
    try {
      let initialPath = "";
      try {
        const u = new URL(url.startsWith("http") ? url : `https://${url}`);
        initialPath = u.searchParams.get("path") || "";
      } catch {}

      const info = await getTeraboxInfo(url);
      if (info.ok) {
        setTeraboxInfo(info);
        setCurrentPath(initialPath);
        setFolderCache({ [initialPath]: info.list });
      } else {
        setError(info.error_message || "Failed to fetch file info. Please check the URL.");
      }
    } catch (err: any) {
      setError(typeof err === "string" ? err : err.message || JSON.stringify(err));
    } finally {
      setIsFetching(false);
    }
  }, [url]);

  const handleOpenFolder = useCallback(
    async (folder: TeraboxFileInfo) => {
      if (!teraboxInfo) return;
      const targetPath =
        folder.path || (currentPath ? `${currentPath}/${folder.name}` : `/${folder.name}`);
      if (folderCache[targetPath]) {
        setCurrentPath(targetPath);
        return;
      }
      setIsLoadingFolder(true);
      try {
        const files = await getFolderContents(teraboxInfo.surl || url, targetPath);
        setFolderCache((prev) => ({ ...prev, [targetPath]: files }));
        setCurrentPath(targetPath);
      } catch (err: any) {
        setError(typeof err === "string" ? err : err.message || "Failed to open folder");
      } finally {
        setIsLoadingFolder(false);
      }
    },
    [teraboxInfo, currentPath, folderCache, url]
  );

  const handleNavigatePath = useCallback(
    async (targetPath: string) => {
      if (!teraboxInfo || targetPath === currentPath) return;
      if (folderCache[targetPath]) {
        setCurrentPath(targetPath);
        return;
      }
      setIsLoadingFolder(true);
      try {
        const files = await getFolderContents(teraboxInfo.surl || url, targetPath);
        setFolderCache((prev) => ({ ...prev, [targetPath]: files }));
        setCurrentPath(targetPath);
      } catch (err: any) {
        setError(typeof err === "string" ? err : err.message || "Failed to navigate to folder");
      } finally {
        setIsLoadingFolder(false);
      }
    },
    [teraboxInfo, currentPath, folderCache, url]
  );

  const checkSignInBeforeDownload = useCallback(async (): Promise<boolean> => {
    if (teraboxCookie.trim() || hasDismissedGuestPrompt) return true;
    try {
      const proceed = await confirm(
        "You are downloading without signing in to TeraBox.\n\n• TeraBox restricts anonymous downloads for large files (>20MB) or may return HTTP 403 Forbidden.\n• Signing in unlocks full original file sizes and maximum download speed.\n\nWould you like to sign in now, or continue as guest?",
        {
          title: "Sign-In Recommended",
          kind: "info",
          okLabel: "Sign In Now",
          cancelLabel: "Continue as Guest",
        }
      );
      if (proceed) {
        setSettingsTab("cookie");
        setShowSettings(true);
        return false;
      }
      setHasDismissedGuestPrompt(true);
      return true;
    } catch {
      return true;
    }
  }, [teraboxCookie, hasDismissedGuestPrompt]);

  const queueFiles = useCallback(
    (files: TeraboxFileInfo[], info: TeraboxInfo) => {
      addToQueue(
        files,
        {
          shareid: info.shareid,
          uk: info.uk,
          sign: info.sign,
          timestamp: info.timestamp,
          mode: downloadMode,
          surl: info.surl || undefined,
        },
        downloadDir || undefined,
        preserveFolderStructure
      );
      startQueue();
      setMobileTab("queue");
    },
    [addToQueue, downloadMode, downloadDir, preserveFolderStructure, startQueue]
  );

  const handleDownloadFolder = useCallback(
    async (folder: TeraboxFileInfo) => {
      if (!teraboxInfo) return;
      if (!(await checkSignInBeforeDownload())) return;

      const targetPath =
        folder.path || (currentPath ? `${currentPath}/${folder.name}` : `/${folder.name}`);
      setIsQueuingFolder(folder.name);
      try {
        const files = await getFolderFilesRecursive(teraboxInfo.surl || url, targetPath);
        if (files.length === 0) {
          setError(`Folder "${folder.name}" is empty or has no downloadable files.`);
          return;
        }
        queueFiles(files, teraboxInfo);
      } catch (err: any) {
        setError(
          typeof err === "string" ? err : err.message || `Failed to queue folder "${folder.name}"`
        );
      } finally {
        setIsQueuingFolder(null);
      }
    },
    [teraboxInfo, currentPath, url, checkSignInBeforeDownload, queueFiles]
  );

  const handleSelectFolder = useCallback(
    async (folder: TeraboxFileInfo) => {
      if (!teraboxInfo) return;
      const targetPath =
        folder.path || (currentPath ? `${currentPath}/${folder.name}` : `/${folder.name}`);
      setIsLoadingFolder(true);
      try {
        const files = await getFolderContents(teraboxInfo.surl || url, targetPath);
        setFolderCache((prev) => ({ ...prev, [targetPath]: files }));
        setSelectedFiles((prev) => {
          const next = new Set(prev);
          files.filter((f) => !f.is_dir).forEach((f) => next.add(f.fs_id));
          return next;
        });
      } catch (err: any) {
        setError(
          typeof err === "string" ? err : err.message || `Failed to select files in "${folder.name}"`
        );
      } finally {
        setIsLoadingFolder(false);
      }
    },
    [teraboxInfo, currentPath, url]
  );

  const handleDownloadFile = useCallback(
    async (file: TeraboxFileInfo) => {
      if (!teraboxInfo || file.is_dir) return;
      if (!(await checkSignInBeforeDownload())) return;
      queueFiles([file], teraboxInfo);
    },
    [teraboxInfo, checkSignInBeforeDownload, queueFiles]
  );

  const handleDownloadSelected = async () => {
    if (!teraboxInfo) return;
    if (!(await checkSignInBeforeDownload())) return;
    const allKnown = Object.values(folderCache).flat();
    const source = allKnown.length > 0 ? allKnown : teraboxInfo.list;
    const filesToDownload = source.filter(
      (f, idx, arr) =>
        selectedFiles.has(f.fs_id) && !f.is_dir && arr.findIndex((x) => x.fs_id === f.fs_id) === idx
    );
    queueFiles(filesToDownload, teraboxInfo);
    setSelectedFiles(new Set());
  };

  const healthyCount = endpointStats.filter(
    (e) => e.healthy && !e.is_offline && !e.circuit_open
  ).length;

  return (
    <div className="h-screen h-[100dvh] flex flex-col bg-background text-foreground overflow-hidden select-none">
      <header className="glass-panel border-b border-border/60 px-3 sm:px-4 md:px-6 py-2.5 pt-[calc(0.625rem+var(--sat))] flex items-center justify-between shrink-0 z-30">
        <div className="flex items-center gap-2.5 sm:gap-3">
          <div className="relative group cursor-default">
            <img
              src="/logo.svg"
              alt="Teralace Logo"
              className="w-7 h-7 sm:w-8 sm:h-8 object-contain transition-transform duration-200 group-hover:scale-105 drop-shadow-sm"
            />
          </div>
          <div className="flex items-center gap-1.5 sm:gap-2">
            <span className="font-bold text-sm sm:text-base md:text-lg tracking-tight text-foreground">
              Teralace
            </span>
            <span className="text-[10px] bg-primary/10 text-primary border border-primary/20 px-1.5 py-0.5 rounded-full font-mono font-medium">
              v{currentAppVersion}
            </span>
          </div>
        </div>

        <div className="flex items-center gap-2 sm:gap-2.5">
          {(activeDownloadingCount > 0 || totalSpeed > 0) && (
            <div className="hidden sm:flex items-center gap-1.5 px-2.5 sm:px-3 py-1 rounded-full text-xs font-mono font-semibold bg-primary/10 text-primary border border-primary/25 shadow-sm shadow-primary/10">
              <Zap className="h-3.5 w-3.5 fill-current" />
              <span>{formatSpeed(totalSpeed)}</span>
            </div>
          )}

          <div
            role="button"
            tabIndex={0}
            onClick={() => {
              setShowSettings(true);
              setSettingsTab("api");
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                setShowSettings(true);
                setSettingsTab("api");
              }
            }}
            className={cn(
              "hidden sm:flex items-center gap-2 px-3 py-1 rounded-full text-xs font-medium cursor-pointer transition-all border focus:outline-none focus:ring-1 focus:ring-ring",
              healthyCount > 0
                ? "bg-muted/40 hover:bg-muted/80 border-border/60 hover:border-border text-foreground"
                : "bg-amber-500/10 text-amber-500 border-amber-500/30 hover:bg-amber-500/20"
            )}
          >
            <span
              className={cn(
                "inline-flex rounded-full h-2 w-2",
                healthyCount > 0 ? "bg-emerald-500" : "bg-amber-400"
              )}
            />
            <span className="text-[11px] text-muted-foreground font-medium">Resolver:</span>
            {healthyCount > 0 ? (
              <span className="text-emerald-500 font-semibold">{healthyCount} API Active</span>
            ) : (
              <span className="font-semibold text-amber-500">
                Direct Scraper ({teraboxCookie ? "Cookie" : "Guest"})
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1">
          {!isAndroid && (
            <Button
              variant="ghost"
              size="icon"
              className="h-9 w-9 sm:h-8 sm:w-8 text-muted-foreground hover:text-foreground transition-colors"
              onClick={() => openDownloadDir(downloadDir || undefined)}
              title="Open Download Folder"
              aria-label="Open download folder"
            >
              <FolderOpen className="h-4 w-4" />
            </Button>
          )}
          <ThemeToggle />
          <Button
            variant="ghost"
            size="icon"
            className="h-9 w-9 sm:h-8 sm:w-8 text-muted-foreground hover:text-foreground transition-colors"
            onClick={() => setShowSettings(true)}
            title="Settings & Config"
            aria-label="Settings and configuration"
          >
            <Settings className="h-4 w-4" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            className="h-9 w-9 sm:h-8 sm:w-8 text-muted-foreground hover:text-destructive hover:bg-destructive/10 transition-colors"
            onClick={handleQuitApp}
            title="Quit Teralace Completely"
            aria-label="Quit Teralace completely"
          >
            <Power className="h-4 w-4" />
          </Button>
        </div>
      </header>

      <div
        role="tablist"
        aria-label="Views"
        className="flex md:hidden border-b bg-card/60 backdrop-blur-sm text-xs font-medium shrink-0"
      >
        <button
          role="tab"
          aria-selected={mobileTab === "source"}
          onClick={() => setMobileTab("source")}
          className={cn(
            "flex-1 py-3 min-h-[44px] flex items-center justify-center gap-1.5 border-b-2 transition-all",
            mobileTab === "source"
              ? "border-primary text-primary font-semibold bg-primary/5"
              : "border-transparent text-muted-foreground hover:text-foreground"
          )}
        >
          <Layers className="h-3.5 w-3.5" />
          <span>Explorer</span>
          {teraboxInfo && (
            <span className="text-[10px] bg-primary/10 text-primary px-1.5 py-0.2 rounded-full font-mono">
              {teraboxInfo.list.length}
            </span>
          )}
        </button>
        <button
          role="tab"
          aria-selected={mobileTab === "queue"}
          onClick={() => setMobileTab("queue")}
          className={cn(
            "flex-1 py-3 min-h-[44px] flex items-center justify-center gap-1.5 border-b-2 transition-all",
            mobileTab === "queue"
              ? "border-primary text-primary font-semibold bg-primary/5"
              : "border-transparent text-muted-foreground hover:text-foreground"
          )}
        >
          <FileDown className="h-3.5 w-3.5" />
          <span>Queue</span>
          {queue.length > 0 && (
            <span className="text-[10px] bg-primary/15 text-primary px-1.5 py-0.2 rounded-full font-mono font-bold">
              {activeDownloadingCount > 0
                ? `${activeDownloadingCount}/${queue.length}`
                : queue.length}
            </span>
          )}
        </button>
      </div>

      <main className="flex-1 grid grid-cols-12 gap-3 md:gap-5 p-3 md:p-5 overflow-hidden">
        <div
          className={cn(
            "col-span-12 md:col-span-5 lg:col-span-4 flex flex-col gap-3 md:gap-4 overflow-hidden",
            mobileTab !== "source" && "hidden md:flex"
          )}
        >
          <Card className="shrink-0 border-border/70 shadow-sm bg-card/70 backdrop-blur-sm">
            <CardHeader className="pb-2 pt-3 px-3.5 md:px-4">
              <div className="flex items-center justify-between">
                <CardTitle className="text-xs font-semibold text-foreground flex items-center gap-1.5">
                  <Link className="h-3.5 w-3.5 text-primary" /> Share Link
                </CardTitle>
                {teraboxInfo?.resolved_by && (
                  <span className="text-[10px] bg-emerald-500/10 text-emerald-500 border border-emerald-500/20 px-2 py-0.5 rounded-full font-medium">
                    via {teraboxInfo.resolved_by}
                  </span>
                )}
              </div>
            </CardHeader>
            <CardContent className="px-3.5 md:px-4 pb-3 space-y-2">
              <div className="flex gap-2">
                <div className="relative flex-1">
                  <Input
                    id="share-link-input"
                    placeholder="Paste TeraBox link..."
                    className="text-xs pr-14 pl-3 h-9 bg-background/60 focus-visible:ring-1"
                    value={url}
                    aria-label="TeraBox share link"
                    onChange={(e) => setUrl(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && handleFetch()}
                  />
                  <div className="absolute right-1 top-1 flex items-center gap-0.5">
                    {url ? (
                      <button
                        onClick={() => setUrl("")}
                        className="h-7 w-7 flex items-center justify-center text-muted-foreground hover:text-foreground rounded-md transition-colors active:scale-95"
                        title="Clear"
                        aria-label="Clear link input"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    ) : !isAndroid ? (
                      <button
                        onClick={handlePasteClipboard}
                        className="h-7 w-7 flex items-center justify-center text-muted-foreground hover:text-primary rounded-md transition-colors active:scale-95"
                        title="Paste from clipboard"
                        aria-label="Paste link from clipboard"
                      >
                        <Clipboard className="h-3.5 w-3.5" />
                      </button>
                    ) : null}
                  </div>
                </div>
                <Button
                  onClick={handleFetch}
                  disabled={isFetching || !url.trim()}
                  size="sm"
                  className="h-9 px-3.5 font-medium shadow-sm transition-all"
                >
                  {isFetching ? <Loader2 className="h-4 w-4 animate-spin" /> : "Fetch"}
                </Button>
              </div>

              <div className="flex items-center gap-1 text-[10px] text-muted-foreground/75 truncate pt-0.5">
                <span className="shrink-0 font-medium">Supports:</span>
                <span className="truncate font-mono opacity-80">
                  {SUPPORTED_MIRRORS.join(" • ")}
                </span>
              </div>

              {error && (
                <div
                  role="alert"
                  className="text-xs text-destructive bg-destructive/10 p-2.5 rounded-lg border border-destructive/20 flex items-start gap-2 animate-in fade-in duration-200"
                >
                  <AlertCircle className="h-4 w-4 shrink-0 mt-0.5" aria-hidden="true" />
                  <div className="flex-1 whitespace-pre-line leading-relaxed text-[11px]">
                    {error}
                  </div>
                  <button
                    onClick={() => setError(null)}
                    aria-label="Dismiss error message"
                    className="opacity-60 hover:opacity-100 transition-opacity"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              )}
            </CardContent>
          </Card>

          <Card className="flex-1 flex flex-col overflow-hidden border-border/70 shadow-sm bg-card/70 backdrop-blur-sm">
            <CardHeader className="py-2.5 px-3.5 md:px-4 border-b border-border/60 flex flex-row items-center justify-between shrink-0 bg-muted/20">
              <CardTitle className="text-xs font-semibold text-foreground flex items-center gap-1.5">
                <Layers className="h-3.5 w-3.5 text-primary" />
                <span>Files {teraboxInfo && `(${currentFiles.length})`}</span>
              </CardTitle>
              {teraboxInfo && (
                <SelectAllButton
                  files={currentFiles}
                  selectedFiles={selectedFiles}
                  onSelectionChange={setSelectedFiles}
                />
              )}
            </CardHeader>

            <CardContent className="flex-1 overflow-y-auto p-2.5 md:p-3 flex flex-col">
              {isQueuingFolder && (
                <div className="mb-2 p-2 bg-primary/10 border border-primary/20 rounded-xl flex items-center gap-2 text-xs text-primary shrink-0">
                  <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                  <span className="truncate">
                    Scanning and queuing all files in{" "}
                    <strong className="font-semibold">{isQueuingFolder}</strong>...
                  </span>
                </div>
              )}
              {teraboxInfo ? (
                <FileList
                  files={currentFiles}
                  selectedFiles={selectedFiles}
                  onSelectionChange={setSelectedFiles}
                  onPreview={(file) => {
                    if (file.direct_link) {
                      setPreviewMediaUrl(file.direct_link);
                      setPreviewMediaName(file.name);
                    }
                  }}
                  onOpenFolder={handleOpenFolder}
                  currentPath={currentPath}
                  onNavigatePath={handleNavigatePath}
                  isLoadingFolder={isLoadingFolder}
                  onDownloadFolder={handleDownloadFolder}
                  onSelectFolder={handleSelectFolder}
                  onDownloadFile={handleDownloadFile}
                />
              ) : (
                <div className="h-full flex flex-col items-center justify-center text-muted-foreground opacity-50 p-6 text-center select-none">
                  <div className="w-12 h-12 rounded-2xl bg-muted flex items-center justify-center mb-3">
                    <FolderOpen className="h-6 w-6 opacity-60" />
                  </div>
                  <p className="text-xs font-semibold text-foreground">No files loaded</p>
                  <p className="text-[11px] text-muted-foreground mt-1 max-w-[220px]">
                    Paste a TeraBox share link above and click Fetch to browse contents
                  </p>
                </div>
              )}
            </CardContent>

            <div className="p-3 pb-[calc(0.75rem+var(--sab))] md:pb-3 border-t border-border/60 bg-muted/20 shrink-0 space-y-2">
              {!teraboxCookie && teraboxInfo && (
                <div className="flex items-center justify-between text-[11px] text-amber-500/95 bg-amber-500/10 border border-amber-500/20 px-2.5 py-1.5 rounded-lg">
                  <div className="flex items-center gap-1.5 truncate">
                    <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                    <span className="truncate">
                      Guest mode: files &gt;20MB require TeraBox sign-in
                    </span>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      setSettingsTab("cookie");
                      setShowSettings(true);
                    }}
                    className="shrink-0 font-semibold text-primary hover:underline ml-2"
                  >
                    Sign In
                  </button>
                </div>
              )}
              <Button
                className="w-full h-10 sm:h-9 font-medium shadow-sm transition-all"
                onClick={handleDownloadSelected}
                disabled={selectedCount === 0}
              >
                <FileDown className="mr-2 h-4 w-4" />
                {selectedCount > 0 ? (
                  <span>
                    Download Selected ({selectedCount} • {formatBytes(selectedSize)})
                  </span>
                ) : (
                  <span>Select Files to Download</span>
                )}
              </Button>
            </div>
          </Card>
        </div>

        <div
          className={cn(
            "col-span-12 md:col-span-7 lg:col-span-8 flex flex-col overflow-hidden",
            mobileTab !== "queue" && "hidden md:flex"
          )}
        >
          <QueuePanel
            queue={queue}
            isProcessing={isProcessing}
            maxConcurrent={maxConcurrent}
            activeDownloadingCount={activeDownloadingCount}
            hasActiveOrPending={hasActiveOrPending}
            totalSpeed={totalSpeed}
            hasNotifPermission={hasNotifPermission}
            dismissedNotifBanner={dismissedNotifBanner}
            onDismissNotifBanner={() => setDismissedNotifBanner(true)}
            onEnableNotifications={handleEnableNotifications}
            onToggleQueue={hasActiveOrPending && isProcessing ? pauseQueue : startQueue}
            onRequestClearCompleted={() => {
              if (queue.some((i) => i.status === "completed")) {
                setDeleteConfirmation({ type: "completed" });
                setDeleteFromStorage(true);
              }
            }}
            onRequestClearAll={() => {
              if (queue.length > 0) {
                setDeleteConfirmation({ type: "all" });
                setDeleteFromStorage(false);
              }
            }}
            onPauseItem={pauseItem}
            onResumeItem={resumeItem}
            onRemoveItem={(item) => {
              setDeleteConfirmation({ type: "single", item });
              setDeleteFromStorage(item.status === "completed");
            }}
            onRetryItem={retryItem}
            onOpenFile={handleOpenFile}
            onOpenCookieSettings={() => {
              setShowSettings(true);
              setSettingsTab("cookie");
            }}
            onPreview={(mediaUrl, mediaName) => {
              setPreviewMediaUrl(mediaUrl);
              setPreviewMediaName(mediaName);
            }}
          />
        </div>
      </main>

      <MediaPreviewModal
        url={previewMediaUrl}
        name={previewMediaName}
        onClose={() => setPreviewMediaUrl(null)}
      />

      <SettingsModal
        open={showSettings}
        activeTab={settingsTab}
        onTabChange={setSettingsTab}
        currentAppVersion={currentAppVersion}
        downloadDir={downloadDir}
        onDownloadDirChange={setDownloadDir}
        onBrowseDir={handleBrowse}
        preserveFolderStructure={preserveFolderStructure}
        onPreserveFolderStructureChange={setPreserveFolderStructure}
        maxConcurrent={maxConcurrent}
        onMaxConcurrentChange={setMaxConcurrent}
        maxOverallLimit={maxOverallLimit}
        onMaxOverallLimitChange={setMaxOverallLimit}
        hasNotifPermission={hasNotifPermission}
        onEnableNotifications={handleEnableNotifications}
        apiEndpoints={apiEndpoints}
        endpointStats={endpointStats}
        isPingingEndpoints={isPingingEndpoints}
        onPingEndpoints={() => void pingEndpointsList(apiEndpoints)}
        onAddEndpoint={handleAddEndpoint}
        onToggleEndpoint={handleToggleEndpoint}
        onDeleteEndpoint={handleDeleteEndpoint}
        indexsubtitleApiKey={indexsubtitleApiKey}
        onIndexsubtitleApiKeyChange={setIndexsubtitleApiKey}
        teraboxCookie={teraboxCookie}
        onTeraboxCookieChange={setTeraboxCookie}
        cookieCapturedSuccess={cookieCapturedSuccess}
        isLoggingIn={isLoggingIn}
        onOpenLogin={handleOpenLogin}
        onCancelLogin={handleCancelLogin}
        isCheckingUpdate={isCheckingUpdate}
        updateResult={updateResult}
        updateError={updateError}
        onCheckForUpdates={handleCheckForUpdates}
        onQuitApp={handleQuitApp}
        onCancel={handleCancelSettings}
        onSave={handleSaveSettings}
      />

      <DeleteConfirmModal
        confirmation={deleteConfirmation}
        completedCount={queue.filter((i) => i.status === "completed").length}
        deleteFromStorage={deleteFromStorage}
        isDeleting={isDeleting}
        onDeleteFromStorageChange={setDeleteFromStorage}
        onCancel={() => setDeleteConfirmation(null)}
        onConfirm={handleConfirmDelete}
      />
    </div>
  );
}
