import { memo } from "react";
import {
  ArrowDown,
  Bell,
  BellOff,
  CheckCircle2,
  ExternalLink,
  FileDown,
  FolderOpen,
  ListX,
  Pause,
  Play,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { Button } from "./ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "./ui/card";
import { formatBytes, formatEta, formatSpeed, openDownloadDir } from "../lib/api";
import { getParentDirectory } from "../lib/queue-helpers";
import { cn, isAndroid } from "../lib/utils";
import type { QueueItem } from "../hooks/use-download-queue";

interface QueuePanelProps {
  queue: QueueItem[];
  isProcessing: boolean;
  maxConcurrent: number;
  activeDownloadingCount: number;
  hasActiveOrPending: boolean;
  totalSpeed: number;
  hasNotifPermission: boolean | null;
  dismissedNotifBanner: boolean;
  onDismissNotifBanner: () => void;
  onEnableNotifications: () => void;
  onToggleQueue: () => void;
  onRequestClearCompleted: () => void;
  onRequestClearAll: () => void;
  onPauseItem: (id: string) => void;
  onResumeItem: (id: string) => void;
  onRemoveItem: (item: QueueItem) => void;
  onRetryItem: (id: string) => void;
  onOpenFile: (item: QueueItem) => void;
  onOpenCookieSettings: () => void;
  onPreview: (url: string, name: string) => void;
}

export function QueuePanel({
  queue,
  isProcessing,
  maxConcurrent,
  activeDownloadingCount,
  hasActiveOrPending,
  totalSpeed,
  hasNotifPermission,
  dismissedNotifBanner,
  onDismissNotifBanner,
  onEnableNotifications,
  onToggleQueue,
  onRequestClearCompleted,
  onRequestClearAll,
  onPauseItem,
  onResumeItem,
  onRemoveItem,
  onRetryItem,
  onOpenFile,
  onOpenCookieSettings,
  onPreview,
}: QueuePanelProps) {
  const completedCount = queue.filter((i) => i.status === "completed").length;
  const pausedCount = queue.filter((i) => i.status === "paused").length;
  const pendingCount = queue.filter((i) => i.status === "pending").length;

  return (
    <Card className="h-full flex flex-col overflow-hidden border border-border/70 shadow-sm bg-card/70 backdrop-blur-sm">
      <CardHeader className="py-2.5 px-3.5 md:px-4 border-b border-border/60 flex flex-row items-center justify-between bg-muted/20 shrink-0">
        <div className="flex items-center gap-2">
          <CardTitle className="text-xs font-semibold text-foreground flex items-center gap-1.5">
            <FileDown className="h-3.5 w-3.5 text-primary" /> Download Queue
          </CardTitle>
          <span className="text-[10px] bg-primary/10 text-primary border border-primary/20 px-2 py-0.5 rounded-full font-mono font-bold">
            {queue.length}
          </span>
          <span className="text-[11px] text-muted-foreground hidden sm:inline font-mono">
            ({maxConcurrent === 1 ? "Sequential" : `Parallel: ${maxConcurrent}`})
          </span>
        </div>

        <div className="flex items-center gap-1.5">
          <Button
            variant="outline"
            size="sm"
            onClick={onToggleQueue}
            disabled={
              queue.length === 0 ||
              (!hasActiveOrPending && queue.every((i) => i.status === "completed"))
            }
            className="h-7 text-xs px-2.5 border-border/70"
            aria-label={
              hasActiveOrPending
                ? isProcessing
                  ? "Pause download queue"
                  : "Resume download queue"
                : "Start download queue"
            }
          >
            {hasActiveOrPending && isProcessing ? (
              <>
                <Pause className="mr-1.5 h-3 w-3 fill-current" /> Pause
              </>
            ) : hasActiveOrPending && !isProcessing ? (
              <>
                <Play className="mr-1.5 h-3 w-3 fill-current" /> Resume
              </>
            ) : (
              <>
                <Play className="mr-1.5 h-3 w-3 fill-current" /> Start
              </>
            )}
          </Button>
          <Button
            variant="ghost"
            size="icon"
            onClick={onRequestClearCompleted}
            disabled={completedCount === 0}
            title="Clear Completed"
            aria-label="Clear completed downloads"
            className="h-7 w-7 text-muted-foreground hover:text-emerald-500 transition-colors disabled:opacity-30"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            onClick={onRequestClearAll}
            disabled={queue.length === 0}
            title="Clear All Tasks"
            aria-label="Clear all tasks"
            className="h-7 w-7 text-muted-foreground hover:text-destructive transition-colors disabled:opacity-30"
          >
            <ListX className="h-3.5 w-3.5" />
          </Button>
        </div>
      </CardHeader>

      {isAndroid && hasNotifPermission === false && !dismissedNotifBanner && (
        <div className="mx-3 sm:mx-4 mt-3 p-3 rounded-xl border border-amber-500/30 bg-amber-500/10 text-amber-200/90 flex items-start gap-3 text-xs animate-in fade-in slide-in-from-top-2 duration-200 shrink-0">
          <div className="p-1.5 rounded-lg bg-amber-500/20 text-amber-400 shrink-0 mt-0.5">
            <BellOff className="h-4 w-4" />
          </div>
          <div className="flex-1 min-w-0 space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <span className="font-semibold text-foreground text-xs">
                Enable Notifications for Background Downloads
              </span>
              <button
                type="button"
                onClick={onDismissNotifBanner}
                className="text-muted-foreground hover:text-foreground p-0.5 rounded transition-colors"
                aria-label="Dismiss notification banner"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
            <p className="text-[11px] leading-relaxed text-muted-foreground">
              Android suspends active downloads and background network transfers when your screen turns off or when you switch apps unless notifications are enabled to keep the download service active.
            </p>
            <div className="pt-0.5 flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="default"
                onClick={onEnableNotifications}
                className="h-7 text-xs px-3 bg-amber-600 hover:bg-amber-500 text-white font-medium shadow-sm gap-1.5"
              >
                <Bell className="h-3.5 w-3.5" />
                Enable Notifications
              </Button>
              <button
                type="button"
                onClick={onDismissNotifBanner}
                className="text-[11px] text-muted-foreground hover:text-foreground underline underline-offset-2 px-1"
              >
                Dismiss
              </button>
            </div>
          </div>
        </div>
      )}

      <CardContent className="flex-1 overflow-y-auto p-0">
        {queue.length === 0 ? (
          <div className="h-full flex flex-col items-center justify-center text-muted-foreground opacity-40 p-6 text-center select-none">
            <div className="w-14 h-14 rounded-2xl bg-muted flex items-center justify-center mb-3">
              <FileDown className="h-7 w-7 opacity-60" />
            </div>
            <p className="text-sm font-semibold text-foreground">Queue is empty</p>
            <p className="text-xs text-muted-foreground mt-1 max-w-[260px]">
              Select items from the explorer to begin high-speed chunked multi-stream downloads
            </p>
          </div>
        ) : (
          <div className="divide-y divide-border/50">
            {queue.map((item) => (
              <QueueItemRow
                key={item.id}
                item={item}
                onPause={() => onPauseItem(item.id)}
                onResume={() => onResumeItem(item.id)}
                onRemove={() => onRemoveItem(item)}
                onRetry={() => onRetryItem(item.id)}
                onOpenFile={() => onOpenFile(item)}
                onOpenFolder={
                  isAndroid
                    ? undefined
                    : () => {
                        const folderToOpen =
                          getParentDirectory(item.filePath) ||
                          (item.downloadDir && item.subpath
                            ? `${item.downloadDir}/${item.subpath}`
                            : item.downloadDir || undefined);
                        openDownloadDir(folderToOpen);
                      }
                }
                onOpenCookieSettings={onOpenCookieSettings}
                onPreview={() => {
                  if (item.params.direct_link) {
                    onPreview(item.params.direct_link, item.file.name);
                  }
                }}
              />
            ))}
          </div>
        )}
      </CardContent>

      {queue.length > 0 && (
        <div className="p-2.5 px-3 sm:px-4 pb-[calc(0.625rem+var(--sab))] md:pb-2.5 bg-muted/30 border-t border-border/60 text-[11px] text-muted-foreground flex items-center justify-between shrink-0 font-medium">
          <div className="flex items-center gap-3 flex-wrap">
            <span className="flex items-center gap-1">
              <CheckCircle2 className="h-3.5 w-3.5 text-emerald-500" />
              <span>{completedCount} Completed</span>
            </span>
            <span className="flex items-center gap-1">
              <ArrowDown className="h-3.5 w-3.5 text-primary" />
              <span>{activeDownloadingCount} Downloading</span>
            </span>
            {pausedCount > 0 && <span>{pausedCount} Paused</span>}
            <span>{pendingCount} Pending</span>
          </div>
          {(activeDownloadingCount > 0 || totalSpeed > 0) && (
            <span className="font-mono text-primary font-semibold">
              Total: {formatSpeed(totalSpeed)}
            </span>
          )}
        </div>
      )}
    </Card>
  );
}

interface QueueItemRowProps {
  item: QueueItem;
  onPause: () => void;
  onResume: () => void;
  onRemove: () => void;
  onRetry: () => void;
  onOpenFile: () => void;
  onOpenFolder?: () => void;
  onPreview: () => void;
  onOpenCookieSettings: () => void;
}

const QueueItemRow = memo(function QueueItemRow({
  item,
  onPause,
  onResume,
  onRemove,
  onRetry,
  onOpenFile,
  onOpenFolder,
  onPreview,
  onOpenCookieSettings,
}: QueueItemRowProps) {
  const isActive = item.status === "downloading" || item.status === "fetching_link";
  const isPaused = item.status === "paused";
  const isVideo = item.file.file_type === "video" || item.file.file_type === "audio";

  return (
    <div
      className={cn(
        "p-3 md:p-3.5 min-h-[52px] flex items-center gap-3 transition-colors group select-none animate-in fade-in slide-in-from-top-1 duration-200",
        isActive ? "bg-primary/5" : "hover:bg-accent/30",
        item.status === "completed" && "opacity-90 bg-muted/10"
      )}
    >
      <div className="flex-1 min-w-0">
        <div className="flex justify-between items-center mb-1.5">
          <div className="flex items-center gap-1.5 min-w-0 pr-2">
            <span
              className="font-medium text-xs truncate text-foreground"
              title={item.file.name}
            >
              {item.file.name}
            </span>
            {item.subpath && (
              <span
                className="text-[10px] text-muted-foreground/80 bg-muted/60 px-1.5 py-0.2 rounded font-mono truncate max-w-[180px] shrink-0"
                title={`Destination subfolder: ${item.subpath}`}
              >
                /{item.subpath}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {(item.status === "downloading" || item.status === "pending") && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-muted-foreground hover:text-amber-500 transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onPause();
                }}
                title="Pause Download"
                aria-label={`Pause download ${item.file.name}`}
              >
                <Pause className="h-3.5 w-3.5" />
              </Button>
            )}

            {isPaused && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-amber-500 hover:text-primary hover:bg-primary/10 transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onResume();
                }}
                title="Resume Download"
                aria-label={`Resume download ${item.file.name}`}
              >
                <Play className="h-3.5 w-3.5 fill-current" />
              </Button>
            )}

            {item.status === "completed" && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-emerald-500 hover:text-emerald-400 hover:bg-emerald-500/10 transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenFile();
                }}
                title={isVideo ? "Play / Open File" : "Open File"}
                aria-label={`Open file ${item.file.name}`}
              >
                {isVideo ? (
                  <Play className="h-3.5 w-3.5 fill-current" />
                ) : (
                  <ExternalLink className="h-3.5 w-3.5" />
                )}
              </Button>
            )}

            {item.status === "completed" && onOpenFolder && !isAndroid && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-muted-foreground hover:text-primary transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenFolder();
                }}
                title="Open Destination Folder"
                aria-label={`Open destination folder for ${item.file.name}`}
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </Button>
            )}

            {isVideo && item.params.direct_link && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-muted-foreground hover:text-primary transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onPreview();
                }}
                title="Instant Media Preview"
                aria-label={`Preview media stream for ${item.file.name}`}
              >
                <Play className="h-3.5 w-3.5 fill-current" />
              </Button>
            )}

            {item.status === "error" && (
              <Button
                variant="ghost"
                size="icon"
                className="h-7 w-7 sm:h-6 sm:w-6 text-muted-foreground hover:text-primary transition-colors"
                onClick={(e) => {
                  e.stopPropagation();
                  onRetry();
                }}
                title="Retry Download"
                aria-label={`Retry download for ${item.file.name}`}
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </Button>
            )}

            <span
              className={cn(
                "text-[10px] font-mono px-1.5 py-0.2 rounded font-semibold ml-1 tabular-nums transition-colors duration-200",
                item.status === "completed"
                  ? "bg-emerald-500/10 text-emerald-500 border border-emerald-500/20"
                  : item.status === "error"
                  ? "bg-destructive/10 text-destructive border border-destructive/20"
                  : isPaused
                  ? "bg-amber-500/10 text-amber-500 border border-amber-500/20"
                  : isActive
                  ? "bg-primary/10 text-primary border border-primary/20"
                  : "bg-muted text-muted-foreground"
              )}
            >
              {getStatusBadgeText(item)}
            </span>

            <Button
              variant="ghost"
              size="icon"
              className={cn(
                "h-7 w-7 sm:h-6 sm:w-6 text-muted-foreground transition-colors ml-0.5",
                item.status === "completed"
                  ? "hover:text-destructive hover:bg-destructive/10"
                  : "hover:text-destructive"
              )}
              onClick={(e) => {
                e.stopPropagation();
                onRemove();
              }}
              title={item.status === "completed" ? "Delete task and file" : "Cancel Task"}
              aria-label={`${
                item.status === "completed" ? "Delete task and file" : "Cancel download task"
              } for ${item.file.name}`}
            >
              {item.status === "completed" ? (
                <Trash2 className="h-3.5 w-3.5" />
              ) : (
                <X className="h-3.5 w-3.5" />
              )}
            </Button>
          </div>
        </div>

        <div className="h-1.5 bg-muted/60 rounded-full overflow-hidden relative">
          <div
            className={cn(
              "h-full transition-all duration-300 ease-out-expo relative overflow-hidden",
              item.status === "error"
                ? "bg-destructive"
                : item.status === "completed"
                ? "bg-emerald-500"
                : isPaused
                ? "bg-amber-500"
                : "bg-primary"
            )}
            style={{ width: `${Math.min(item.progress, 100)}%` }}
          >
            {isActive && item.status === "downloading" && (
              <div
                className="absolute inset-0 bg-white/20 animate-progress-sheen pointer-events-none"
                aria-hidden="true"
              />
            )}
          </div>
        </div>

        <div className="flex justify-between items-center mt-1 text-[11px] text-muted-foreground font-mono tabular-nums">
          <span>
            {formatBytes(item.downloaded)} / {formatBytes(item.total)}
          </span>

          <div className="flex items-center gap-2">
            {isActive && (
              <>
                {item.speed > 0 && (
                  <span className="text-[10px] text-muted-foreground/80">
                    ETA: {formatEta(item.total, item.downloaded, item.speed)}
                  </span>
                )}
                <span className="text-primary font-semibold min-w-[55px] text-right">
                  {formatSpeed(item.speed)}
                </span>
              </>
            )}
          </div>
        </div>

        {item.status === "completed" && (
          <div className="flex items-center gap-1.5 text-[10px] text-muted-foreground mt-1 truncate">
            <span>Saved to:</span>
            {!isAndroid && onOpenFolder ? (
              <span
                onClick={(e) => {
                  e.stopPropagation();
                  onOpenFolder();
                }}
                className="text-foreground/90 font-mono underline hover:text-primary cursor-pointer truncate max-w-[280px]"
                title="Click to open destination folder"
              >
                {item.filePath
                  ? item.filePath
                  : item.downloadDir
                  ? `${item.downloadDir}/${item.file.name}`
                  : `Download/Teralace/${item.file.name}`}
              </span>
            ) : (
              <span className="text-foreground/80 font-mono truncate max-w-[280px]">
                {item.filePath
                  ? item.filePath
                  : item.downloadDir
                  ? `${item.downloadDir}/${item.file.name}`
                  : `Download/Teralace/${item.file.name}`}
              </span>
            )}
          </div>
        )}

        {item.error && (
          <div className="mt-1 space-y-1">
            <p
              className="text-[10px] text-destructive break-words leading-tight"
              title={item.error}
            >
              {item.error}
            </p>
            {(item.error.toLowerCase().includes("cookie") ||
              item.error.toLowerCase().includes("user not exists") ||
              item.error.includes("403")) && (
              <div className="flex items-center gap-1.5 pt-0.5">
                <span className="text-[9px] text-amber-400 bg-amber-500/10 border border-amber-500/20 px-1.5 py-0.2 rounded font-medium">
                  Cookie Required
                </span>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onOpenCookieSettings();
                  }}
                  className="text-[9px] text-primary hover:underline font-semibold flex items-center gap-0.5"
                >
                  <span>Add ndus Cookie</span>
                  <span>&rarr;</span>
                </button>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
});

function getStatusBadgeText(item: QueueItem) {
  switch (item.status) {
    case "pending":
      return "Waiting";
    case "fetching_link":
      return "Connecting";
    case "downloading":
      return `${item.progress.toFixed(1)}%`;
    case "paused":
      return `Paused ${item.progress.toFixed(0)}%`;
    case "completed":
      return "Complete";
    case "error":
      return "Failed";
    case "cancelled":
      return "Cancelled";
  }
}
