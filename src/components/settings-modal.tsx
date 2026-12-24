import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  AlertCircle,
  Bell,
  BellOff,
  Bookmark,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Clipboard,
  Code2,
  ExternalLink,
  FolderOpen,
  Gauge,
  HardDrive,
  Info,
  Key,
  Loader2,
  Monitor,
  Moon,
  Plus,
  Power,
  RefreshCw,
  Server,
  Settings,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Sun,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { LogViewer } from "./log-viewer";
import { THEME_PALETTES, useTheme } from "./theme-provider";
import { readClipboardText } from "../lib/clipboard";
import { openAppNotificationSettings } from "../lib/notifications";
import { DEFAULT_MAX_CONCURRENT } from "../lib/settings";
import {
  type ApiEndpointConfig,
  BANDWIDTH_PRESETS,
  type EndpointHealthInfo,
  type UpdateCheckResult,
} from "../lib/types";
import { cn, isAndroid } from "../lib/utils";
import workerScript from "../../cloudflare-worker/worker.js?raw";

export type SettingsTab = "general" | "api" | "cookie" | "logs" | "about";

interface SettingsModalProps {
  open: boolean;
  activeTab: SettingsTab;
  onTabChange: (tab: SettingsTab) => void;
  currentAppVersion: string;
  downloadDir: string;
  onDownloadDirChange: (dir: string) => void;
  onBrowseDir: () => void;
  preserveFolderStructure: boolean;
  onPreserveFolderStructureChange: (value: boolean) => void;
  maxConcurrent: number;
  onMaxConcurrentChange: (value: number) => void;
  maxOverallLimit: number;
  onMaxOverallLimitChange: (value: number) => void;
  hasNotifPermission: boolean | null;
  onEnableNotifications: () => void;
  apiEndpoints: ApiEndpointConfig[];
  endpointStats: EndpointHealthInfo[];
  isPingingEndpoints: boolean;
  onPingEndpoints: () => void;
  onAddEndpoint: (name: string, url: string, token: string) => void;
  onToggleEndpoint: (id: string) => void;
  onDeleteEndpoint: (id: string) => void;
  indexsubtitleApiKey: string;
  onIndexsubtitleApiKeyChange: (key: string) => void;
  teraboxCookie: string;
  onTeraboxCookieChange: (cookie: string) => void;
  cookieCapturedSuccess: boolean;
  isLoggingIn: boolean;
  onOpenLogin: () => void;
  onCancelLogin: () => void;
  isCheckingUpdate: boolean;
  updateResult: UpdateCheckResult | null;
  updateError: string | null;
  onCheckForUpdates: () => void;
  onQuitApp: () => void;
  onCancel: () => void;
  onSave: () => void;
}

export function SettingsModal({
  open,
  activeTab,
  onTabChange,
  currentAppVersion,
  downloadDir,
  onDownloadDirChange,
  onBrowseDir,
  preserveFolderStructure,
  onPreserveFolderStructureChange,
  maxConcurrent,
  onMaxConcurrentChange,
  maxOverallLimit,
  onMaxOverallLimitChange,
  hasNotifPermission,
  onEnableNotifications,
  apiEndpoints,
  endpointStats,
  isPingingEndpoints,
  onPingEndpoints,
  onAddEndpoint,
  onToggleEndpoint,
  onDeleteEndpoint,
  indexsubtitleApiKey,
  onIndexsubtitleApiKeyChange,
  teraboxCookie,
  onTeraboxCookieChange,
  cookieCapturedSuccess,
  isLoggingIn,
  onOpenLogin,
  onCancelLogin,
  isCheckingUpdate,
  updateResult,
  updateError,
  onCheckForUpdates,
  onQuitApp,
  onCancel,
  onSave,
}: SettingsModalProps) {
  const { theme, setTheme, palette, setPalette, materialYou, setMaterialYou } = useTheme();
  const bodyRef = useRef<HTMLDivElement>(null);

  const [newEpName, setNewEpName] = useState("");
  const [newEpUrl, setNewEpUrl] = useState("");
  const [newEpToken, setNewEpToken] = useState("");
  const [copiedBookmarklet, setCopiedBookmarklet] = useState(false);
  const [showWorkerGuide, setShowWorkerGuide] = useState(false);
  const [copiedWorkerScript, setCopiedWorkerScript] = useState(false);

  useEffect(() => {
    if (bodyRef.current) {
      bodyRef.current.scrollTop = 0;
    }
  }, [activeTab]);

  if (!open) return null;

  const healthyCount = endpointStats.filter(
    (e) => e.healthy && !e.is_offline && !e.circuit_open
  ).length;

  const handleAdd = () => {
    if (!newEpName.trim() || !newEpUrl.trim()) return;
    onAddEndpoint(newEpName.trim(), newEpUrl.trim(), newEpToken.trim());
    setNewEpName("");
    setNewEpUrl("");
    setNewEpToken("");
  };

  return (
    <div
      onClick={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-sm p-3 sm:p-4 animate-in fade-in duration-200"
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="settings-modal-title"
        tabIndex={-1}
        className="bg-background border border-border/80 rounded-2xl shadow-2xl w-full max-w-[720px] h-[620px] max-h-[92dvh] sm:max-h-[88vh] flex flex-col overflow-hidden animate-in zoom-in-95 duration-150 outline-none focus:outline-none"
      >
        <div className="flex items-center justify-between border-b border-border/60 px-4 sm:px-5 py-3.5 bg-card/60">
          <h2 id="settings-modal-title" className="text-sm font-semibold flex items-center gap-2">
            <Settings className="h-4 w-4 text-primary" aria-hidden="true" /> Settings & API Routing
          </h2>
          <Button
            variant="ghost"
            size="icon"
            className="h-8 w-8 text-muted-foreground hover:text-foreground"
            onClick={onCancel}
            aria-label="Close settings"
          >
            <X className="h-4 w-4" />
          </Button>
        </div>

        <div
          role="tablist"
          aria-label="Settings categories"
          className="flex border-b border-border/60 bg-muted/20 px-3 sm:px-5 gap-1 sm:gap-2 text-xs shrink-0 overflow-x-auto no-scrollbar"
        >
          {(
            [
              { id: "general", label: "General", icon: HardDrive },
              { id: "api", label: "API Pool & Balancer", icon: Server },
              { id: "cookie", label: "TeraBox Cookie", icon: Key },
              { id: "logs", label: "Logs & Debug", icon: Terminal },
              { id: "about", label: "About", icon: Info },
            ] as const
          ).map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              role="tab"
              id={`tab-${id}`}
              aria-controls={`panel-${id}`}
              aria-selected={activeTab === id}
              onClick={() => onTabChange(id)}
              className={cn(
                "py-2.5 px-2 font-medium border-b-2 transition-colors duration-150 flex items-center gap-1.5 focus:outline-none shrink-0",
                activeTab === id
                  ? "border-primary text-primary"
                  : "border-transparent text-muted-foreground hover:text-foreground"
              )}
            >
              <Icon className="h-3.5 w-3.5" aria-hidden="true" /> {label}
            </button>
          ))}
        </div>

        <div
          ref={bodyRef}
          className={cn(
            "flex-1 p-4 sm:p-5 text-xs min-h-0",
            activeTab === "logs" ? "flex flex-col overflow-hidden" : "overflow-y-auto space-y-4"
          )}
        >
          {activeTab === "general" && (
            <div
              role="tabpanel"
              id="panel-general"
              aria-labelledby="tab-general"
              tabIndex={0}
              className="space-y-4 focus:outline-none animate-in fade-in duration-150"
            >
              <div className="space-y-1.5">
                <label htmlFor="settings-download-dir" className="font-medium text-foreground">
                  Download Destination
                </label>
                <div className="flex gap-2">
                  <Input
                    id="settings-download-dir"
                    value={downloadDir}
                    onChange={(e) => onDownloadDirChange(e.target.value)}
                    placeholder="Default: Downloads/Teralace"
                    className="flex-1 text-xs h-9 font-mono"
                  />
                  {!isAndroid && (
                    <Button
                      variant="outline"
                      size="icon"
                      className="h-9 w-9 shrink-0"
                      onClick={onBrowseDir}
                      aria-label="Browse destination folder"
                    >
                      <FolderOpen className="h-4 w-4" />
                    </Button>
                  )}
                </div>
                <p className="text-[11px] text-muted-foreground">
                  Destination folder for downloaded files and parts (Default: Downloads/Teralace).
                </p>
              </div>

              <div className="flex items-center justify-between p-3 rounded-xl border border-border/60 bg-muted/20">
                <div className="space-y-0.5 pr-2">
                  <label
                    htmlFor="settings-preserve-folder-structure"
                    className="font-medium text-xs text-foreground cursor-pointer"
                  >
                    Preserve Folder Hierarchy
                  </label>
                  <p className="text-[11px] text-muted-foreground">
                    Automatically create local folders and subfolders matching the source directory structure.
                  </p>
                </div>
                <input
                  id="settings-preserve-folder-structure"
                  type="checkbox"
                  checked={preserveFolderStructure}
                  onChange={(e) => onPreserveFolderStructureChange(e.target.checked)}
                  className="h-4 w-4 rounded border-border text-primary focus:ring-primary cursor-pointer shrink-0"
                />
              </div>

              <div className="space-y-1.5">
                <span className="font-medium text-foreground block">Download Concurrency</span>
                <div className="grid grid-cols-2 gap-3">
                  <label
                    className={cn(
                      "flex flex-col items-center justify-center p-3 rounded-xl border cursor-pointer hover:bg-accent/40 transition-all text-center",
                      maxConcurrent === 1
                        ? "border-primary bg-primary/5 shadow-sm"
                        : "border-border/60"
                    )}
                  >
                    <input
                      type="radio"
                      className="hidden"
                      name="concurrency-mode"
                      checked={maxConcurrent === 1}
                      onChange={() => onMaxConcurrentChange(1)}
                    />
                    <span className="font-semibold text-xs text-foreground">Sequential</span>
                    <span className="text-[10px] text-muted-foreground mt-0.5">1 file at a time</span>
                  </label>
                  <label
                    className={cn(
                      "flex flex-col items-center justify-center p-3 rounded-xl border cursor-pointer hover:bg-accent/40 transition-all text-center",
                      maxConcurrent > 1
                        ? "border-primary bg-primary/5 shadow-sm"
                        : "border-border/60"
                    )}
                  >
                    <input
                      type="radio"
                      className="hidden"
                      name="concurrency-mode"
                      checked={maxConcurrent > 1}
                      onChange={() => onMaxConcurrentChange(DEFAULT_MAX_CONCURRENT)}
                    />
                    <span className="font-semibold text-xs text-foreground">Parallel (Recommended)</span>
                    <span className="text-[10px] text-muted-foreground mt-0.5">
                      Up to {DEFAULT_MAX_CONCURRENT} concurrent downloads
                    </span>
                  </label>
                </div>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="settings-bandwidth-limit"
                  className="font-medium text-foreground flex items-center gap-1.5"
                >
                  <Gauge className="h-3.5 w-3.5 text-primary" aria-hidden="true" /> Bandwidth Cap
                </label>
                <select
                  id="settings-bandwidth-limit"
                  className="w-full h-9 p-2 rounded-lg border border-border/80 bg-background text-xs"
                  value={maxOverallLimit}
                  onChange={(e) => onMaxOverallLimitChange(Number(e.target.value))}
                >
                  {BANDWIDTH_PRESETS.map((preset) => (
                    <option key={preset.value} value={preset.value}>
                      {preset.label}
                    </option>
                  ))}
                </select>
              </div>

              <div className="space-y-3 pt-2 border-t border-border/40">
                <div className="space-y-1.5">
                  <span className="font-medium text-foreground block text-xs">Visual Theme</span>
                  <div className="grid grid-cols-3 gap-2">
                    <button
                      type="button"
                      onClick={() => setTheme("light")}
                      className={cn(
                        "flex flex-col items-center justify-center p-2.5 rounded-xl border text-center transition-colors duration-150 hover:bg-accent/40",
                        theme === "light"
                          ? "border-primary bg-primary/10 shadow-sm text-primary font-semibold"
                          : "border-border/60 text-muted-foreground"
                      )}
                      title="Set Light Theme"
                      aria-label="Set Light Theme"
                    >
                      <Sun className="h-4 w-4 mb-1 text-amber-500" />
                      <span className="text-xs">Light</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setTheme("dark")}
                      className={cn(
                        "flex flex-col items-center justify-center p-2.5 rounded-xl border text-center transition-colors duration-150 hover:bg-accent/40",
                        theme === "dark"
                          ? "border-primary bg-primary/10 shadow-sm text-primary font-semibold"
                          : "border-border/60 text-muted-foreground"
                      )}
                      title="Set Dark Theme"
                      aria-label="Set Dark Theme"
                    >
                      <Moon className="h-4 w-4 mb-1 text-primary" />
                      <span className="text-xs">Dark</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setTheme("system")}
                      className={cn(
                        "flex flex-col items-center justify-center p-2.5 rounded-xl border text-center transition-colors duration-150 hover:bg-accent/40",
                        theme === "system"
                          ? "border-primary bg-primary/10 shadow-sm text-primary font-semibold"
                          : "border-border/60 text-muted-foreground"
                      )}
                      title="Set System Default Theme"
                      aria-label="Set System Default Theme"
                    >
                      <Monitor className="h-4 w-4 mb-1 text-muted-foreground" />
                      <span className="text-xs">System</span>
                    </button>
                  </div>
                </div>

                <div className="flex items-center justify-between p-3 rounded-xl border border-border/70 bg-card/60">
                  <div className="flex items-center gap-3">
                    <div className="w-8 h-8 rounded-lg bg-primary/10 flex items-center justify-center text-primary shrink-0">
                      <Sparkles className="h-4 w-4" />
                    </div>
                    <div>
                      <div className="font-semibold text-xs text-foreground flex items-center gap-1.5">
                        Material You
                        {materialYou && (
                          <span className="text-[9px] px-1.5 py-0.5 rounded-full bg-primary/15 text-primary font-medium">
                            Active
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-muted-foreground mt-0.5">
                        {materialYou
                          ? "Using Material 3 tonal surface hierarchy and organic pill geometry."
                          : "Using classic crisp high-contrast mode with standard borders."}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={materialYou}
                    onClick={() => setMaterialYou(!materialYou)}
                    className={cn(
                      "relative inline-flex h-6 w-11 shrink-0 cursor-pointer rounded-full border-2 border-transparent transition-colors duration-200 ease-in-out focus:outline-none",
                      materialYou ? "bg-primary" : "bg-muted-foreground/30"
                    )}
                  >
                    <span
                      className={cn(
                        "pointer-events-none inline-block h-5 w-5 transform rounded-full bg-white shadow-md ring-0 transition duration-200 ease-in-out",
                        materialYou ? "translate-x-5" : "translate-x-0"
                      )}
                    />
                  </button>
                </div>

                <div className="space-y-2">
                  <div className="flex items-center justify-between">
                    <span className="font-medium text-foreground block text-xs">
                      Accent Color Palette
                    </span>
                    {palette === "dynamic" && (
                      <span className="text-[10px] text-primary bg-primary/10 border border-primary/20 px-2 py-0.5 rounded-full font-medium flex items-center gap-1 animate-in fade-in duration-150">
                        <Sparkles className="h-2.5 w-2.5 text-primary" /> Dynamic Monet Active
                      </span>
                    )}
                  </div>
                  <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                    {THEME_PALETTES.map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        onClick={() => setPalette(p.id)}
                        className={cn(
                          "flex items-center gap-2 p-2.5 rounded-xl border text-left transition-all hover:bg-accent/40",
                          palette === p.id
                            ? "border-primary bg-primary/10 shadow-sm"
                            : "border-border/60"
                        )}
                      >
                        <span
                          className="w-3.5 h-3.5 rounded-full border border-white/20 shadow-sm shrink-0"
                          style={{ background: p.color }}
                        />
                        <div className="flex flex-col min-w-0">
                          <span className="font-semibold text-[11px] text-foreground truncate flex items-center gap-1">
                            {p.name}
                            {p.isDynamic && <Sparkles className="h-2.5 w-2.5 text-primary shrink-0" />}
                          </span>
                          <span className="text-[9px] text-muted-foreground truncate">{p.label}</span>
                        </div>
                      </button>
                    ))}
                  </div>
                </div>

                <div className="space-y-2 pt-2 border-t border-border/40">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <div
                        className={cn(
                          "p-2 rounded-xl shrink-0",
                          hasNotifPermission
                            ? "bg-emerald-500/10 text-emerald-500"
                            : "bg-amber-500/10 text-amber-500"
                        )}
                      >
                        {hasNotifPermission ? (
                          <Bell className="h-4 w-4" />
                        ) : (
                          <BellOff className="h-4 w-4" />
                        )}
                      </div>
                      <div>
                        <span className="font-semibold text-xs text-foreground block">
                          System Notifications
                        </span>
                        <span className="text-[10px] text-muted-foreground">
                          {isAndroid
                            ? hasNotifPermission
                              ? "Active • Background downloads enabled"
                              : "Disabled • Background downloads may be stopped"
                            : hasNotifPermission
                            ? "Active • Download start, completion, and error alerts"
                            : "Optional • Enable for download completion alerts"}
                        </span>
                      </div>
                    </div>
                    <span
                      className={cn(
                        "text-[10px] font-medium px-2 py-0.5 rounded-full border",
                        hasNotifPermission
                          ? "bg-emerald-500/10 text-emerald-500 border-emerald-500/20"
                          : "bg-amber-500/10 text-amber-500 border-amber-500/20"
                      )}
                    >
                      {hasNotifPermission ? "Allowed" : "Disabled"}
                    </span>
                  </div>
                  <div className="pt-0.5">
                    <Button
                      type="button"
                      variant={hasNotifPermission ? "outline" : "default"}
                      size="sm"
                      className={cn(
                        "h-8 text-xs px-3 gap-1.5",
                        !hasNotifPermission && "bg-amber-600 hover:bg-amber-500 text-white font-medium"
                      )}
                      onClick={hasNotifPermission ? openAppNotificationSettings : onEnableNotifications}
                    >
                      <Bell className="h-3.5 w-3.5" />
                      {hasNotifPermission ? "Open Notification Settings" : "Enable Notifications"}
                    </Button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {activeTab === "api" && (
            <div
              role="tabpanel"
              id="panel-api"
              aria-labelledby="tab-api"
              tabIndex={0}
              className="space-y-4 focus:outline-none animate-in fade-in duration-150"
            >
              <div className="p-3 bg-muted/30 rounded-xl text-xs space-y-1 border border-border/60">
                <p className="font-semibold text-foreground flex items-center gap-1.5">
                  <ShieldCheck className="h-4 w-4 text-emerald-500" aria-hidden="true" />
                  Dynamic Round-Robin Balancer & Circuit Breaker
                </p>
                <p className="text-muted-foreground text-[11px] leading-relaxed">
                  Requests rotate automatically across active endpoints. If an API returns errors consecutively,
                  the circuit breaker trips and auto-cools for 120 seconds.
                </p>
              </div>

              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <label className="font-semibold text-[11px] uppercase tracking-wider text-muted-foreground">
                    Configured Endpoints ({apiEndpoints.length})
                  </label>
                  <button
                    onClick={onPingEndpoints}
                    disabled={isPingingEndpoints}
                    aria-label="Refresh and probe API endpoint status"
                    className="text-[11px] text-primary hover:underline flex items-center gap-1 disabled:opacity-50"
                  >
                    <RefreshCw className={cn("h-3 w-3", isPingingEndpoints && "animate-spin")} />
                    {isPingingEndpoints ? "Probing..." : "Ping Status"}
                  </button>
                </div>

                {healthyCount === 0 && apiEndpoints.length > 0 && (
                  <div className="p-2.5 bg-amber-500/10 border border-amber-500/25 rounded-xl flex items-start gap-2 text-xs text-amber-600 dark:text-amber-400">
                    <Info className="h-4 w-4 shrink-0 mt-0.5 text-amber-500" />
                    <div className="leading-relaxed">
                      <p className="font-semibold text-foreground">Direct Scraper Active</p>
                      <p className="text-[11px] text-muted-foreground mt-0.5">
                        Remote API endpoints are currently offline or disabled. Teralace is resolving links via its built-in <strong>Direct Scraper</strong> ({teraboxCookie ? "authenticated with session cookie" : "guest mode"}).
                      </p>
                    </div>
                  </div>
                )}

                <div className="space-y-2 max-h-48 overflow-y-auto pr-1">
                  {apiEndpoints.map((ep) => {
                    const stat = endpointStats.find((s) => s.id === ep.id);
                    const isUnchecked = ep.enabled && !stat;
                    const isCircuitOpen = stat?.circuit_open;
                    const isOffline = stat?.is_offline;
                    return (
                      <div
                        key={ep.id}
                        className="p-2.5 border border-border/60 rounded-xl flex items-center justify-between bg-card text-xs hover:border-border transition-colors"
                      >
                        <div className="flex-1 min-w-0 pr-2">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span
                              className={cn(
                                "w-2 h-2 rounded-full shrink-0",
                                !ep.enabled
                                  ? "bg-muted-foreground"
                                  : isUnchecked
                                  ? "bg-amber-400 animate-pulse"
                                  : isOffline
                                  ? "bg-destructive animate-pulse"
                                  : isCircuitOpen
                                  ? "bg-amber-500 animate-pulse"
                                  : "bg-emerald-500"
                              )}
                            />
                            <span className="font-semibold truncate">{ep.name}</span>
                            {isUnchecked && (
                              <span className="text-[10px] text-amber-500 bg-amber-500/10 border border-amber-500/20 px-1.5 py-0.5 rounded font-mono">
                                {isPingingEndpoints ? "Checking..." : "Unchecked"}
                              </span>
                            )}
                            {isOffline && (
                              <span className="text-[10px] text-destructive bg-destructive/10 border border-destructive/20 px-1.5 py-0.5 rounded font-mono">
                                Offline ({stat?.last_error || "unreachable"})
                              </span>
                            )}
                            {isCircuitOpen && !isOffline && (
                              <span className="text-[10px] text-amber-500 bg-amber-500/10 px-1.5 py-0.2 rounded font-mono">
                                Cooldown: {stat?.circuit_remaining_s}s
                              </span>
                            )}
                            {!isUnchecked && !isOffline && !isCircuitOpen && stat && stat.avg_latency_ms > 0 && (
                              <span className="text-[10px] text-emerald-500 font-mono">
                                {stat.avg_latency_ms}ms
                              </span>
                            )}
                          </div>
                          <p className="text-[11px] text-muted-foreground truncate font-mono mt-0.5 opacity-80">
                            {ep.url}
                          </p>
                        </div>
                        <div className="flex items-center gap-1">
                          <Button
                            variant={ep.enabled ? (isOffline ? "destructive" : "outline") : "ghost"}
                            size="sm"
                            className="h-7 text-[10px] px-2.5"
                            onClick={() => onToggleEndpoint(ep.id)}
                          >
                            {!ep.enabled
                              ? "Disabled"
                              : isUnchecked
                              ? isPingingEndpoints
                                ? "Checking"
                                : "Unchecked"
                              : isOffline
                              ? "Offline"
                              : "Active"}
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            className="h-7 w-7 text-muted-foreground hover:text-destructive"
                            onClick={() => onDeleteEndpoint(ep.id)}
                            aria-label={`Delete endpoint ${ep.name}`}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </Button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>

              <div className="p-3.5 bg-gradient-to-r from-primary/10 via-primary/5 to-muted/20 border border-primary/20 rounded-xl space-y-2.5 text-xs">
                <div className="flex items-center justify-between gap-2 flex-wrap">
                  <div className="flex items-center gap-1.5 font-semibold text-foreground text-xs">
                    <Server className="h-4 w-4 text-primary shrink-0" />
                    <span>Self-Host Cloudflare Worker Resolver</span>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <Button
                      variant="secondary"
                      size="sm"
                      className="h-7 text-xs px-2.5 font-medium shrink-0"
                      onClick={() => {
                        try {
                          navigator.clipboard.writeText(workerScript);
                          setCopiedWorkerScript(true);
                          setTimeout(() => setCopiedWorkerScript(false), 3000);
                        } catch (e) {
                          console.error("Clipboard write error:", e);
                        }
                      }}
                    >
                      {copiedWorkerScript ? (
                        <>
                          <Check className="h-3.5 w-3.5 mr-1 text-emerald-400" />
                          Copied worker.js!
                        </>
                      ) : (
                        <>
                          <Code2 className="h-3.5 w-3.5 mr-1 text-primary" />
                          Copy worker.js Script
                        </>
                      )}
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      className="h-7 text-xs px-2 text-muted-foreground hover:text-foreground shrink-0"
                      onClick={() => setShowWorkerGuide(!showWorkerGuide)}
                    >
                      <span>{showWorkerGuide ? "Hide Guide" : "Setup Guide"}</span>
                      {showWorkerGuide ? (
                        <ChevronUp className="h-3.5 w-3.5 ml-1" />
                      ) : (
                        <ChevronDown className="h-3.5 w-3.5 ml-1" />
                      )}
                    </Button>
                  </div>
                </div>

                <p className="text-[11px] text-muted-foreground leading-relaxed">
                  Deploy our ready-to-use Cloudflare Worker for a private, paginated TeraBox resolver (free tier includes 100,000 requests/day).
                </p>

                {showWorkerGuide && (
                  <div className="space-y-2.5 pt-2 border-t border-border/50 text-[11px] animate-in fade-in duration-200">
                    <div className="space-y-2 bg-background/60 p-3 rounded-lg border border-border/50">
                      <p className="text-muted-foreground leading-normal">
                        1. Create a Worker at{" "}
                        <a
                          href="https://dash.cloudflare.com/"
                          target="_blank"
                          rel="noreferrer"
                          className="text-primary hover:underline font-medium inline-flex items-center gap-0.5"
                        >
                          dash.cloudflare.com <ExternalLink className="h-2.5 w-2.5" />
                        </a>{" "}
                        and click <strong>Edit Code</strong>.
                      </p>
                      <p className="text-muted-foreground leading-normal">
                        2. Paste the copied <code className="font-mono text-primary">worker.js</code> script and deploy.
                      </p>
                      <p className="text-muted-foreground leading-normal">
                        3. Add your worker URL below (optionally configure <code className="font-mono text-primary">AUTH_TOKEN</code> and <code className="font-mono text-primary">TERABOX_COOKIE</code> in Worker secrets).
                      </p>
                    </div>
                  </div>
                )}
              </div>

              <div className="border-t border-border/60 pt-3 space-y-2">
                <label
                  htmlFor="settings-new-ep-name"
                  className="font-semibold text-xs text-foreground block"
                >
                  Add Custom Endpoint
                </label>
                <div className="grid grid-cols-2 gap-2">
                  <Input
                    id="settings-new-ep-name"
                    placeholder="Provider Name (e.g. My Worker API)"
                    value={newEpName}
                    onChange={(e) => setNewEpName(e.target.value)}
                    className="text-xs h-8"
                    aria-label="Provider Name"
                  />
                  <Input
                    placeholder="Auth Token (Optional)"
                    value={newEpToken}
                    onChange={(e) => setNewEpToken(e.target.value)}
                    className="text-xs h-8"
                    aria-label="Auth Token"
                  />
                </div>
                <div className="flex gap-2">
                  <Input
                    placeholder="Base URL: https://my-worker.workers.dev/"
                    value={newEpUrl}
                    onChange={(e) => setNewEpUrl(e.target.value)}
                    className="flex-1 text-xs h-8 font-mono"
                    aria-label="Base URL"
                  />
                  <Button
                    size="sm"
                    className="h-8 px-3"
                    onClick={handleAdd}
                    disabled={!newEpName || !newEpUrl}
                  >
                    <Plus className="h-3.5 w-3.5 mr-1" /> Add
                  </Button>
                </div>
              </div>

              <div className="border-t border-border/60 pt-3 space-y-1.5">
                <label
                  htmlFor="settings-indexsubtitle-key"
                  className="font-semibold text-xs text-foreground block"
                >
                  Optional Fallback Resolver Key (indexsubtitle)
                </label>
                <Input
                  id="settings-indexsubtitle-key"
                  type="password"
                  placeholder="Optional (or set INDEXSUBTITLE_API_KEY env var)"
                  value={indexsubtitleApiKey}
                  onChange={(e) => onIndexsubtitleApiKeyChange(e.target.value)}
                  className="text-xs h-8 font-mono"
                />
                <p className="text-[10.5px] text-muted-foreground">
                  No third-party resolver key is hardcoded in source. Leave empty to use only your API pool and direct scraper.
                </p>
              </div>
            </div>
          )}

          {activeTab === "cookie" && (
            <div
              role="tabpanel"
              id="panel-cookie"
              aria-labelledby="tab-cookie"
              tabIndex={0}
              className="space-y-3.5 focus:outline-none animate-in fade-in duration-150"
            >
              {cookieCapturedSuccess && (
                <div className="p-3 bg-emerald-500/15 border border-emerald-500/30 rounded-xl flex items-center gap-2.5 text-xs text-emerald-400 animate-in fade-in zoom-in-95 duration-200">
                  <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-400" />
                  <div>
                    <p className="font-semibold text-emerald-400">
                      TeraBox Session Cookie Captured Successfully!
                    </p>
                    <p className="text-[11px] opacity-90">
                      Your <code className="font-mono font-bold">ndus</code> token was automatically detected and saved.
                    </p>
                  </div>
                </div>
              )}

              <div className="p-3.5 bg-gradient-to-r from-primary/10 via-primary/5 to-muted/20 border border-primary/20 rounded-xl space-y-2.5">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-xs text-foreground flex items-center gap-1.5">
                    <Sparkles className="h-4 w-4 text-amber-400" /> One-Tap Sign In (Auto-Capture)
                  </span>
                  <span className="text-[10px] bg-primary/10 text-primary border border-primary/20 px-2 py-0.5 rounded-full font-medium">
                    Recommended
                  </span>
                </div>
                <p className="text-[11px] text-muted-foreground leading-relaxed">
                  Opens a login window. Once signed in, Teralace automatically captures your session token and saves it without needing DevTools.
                </p>
                <div className="flex items-center gap-2 flex-wrap">
                  <Button
                    onClick={onOpenLogin}
                    disabled={isLoggingIn}
                    className="w-full sm:w-auto h-8 px-4 text-xs font-semibold flex items-center gap-2 shadow-sm"
                  >
                    {isLoggingIn ? (
                      <>
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        Waiting for login...
                      </>
                    ) : (
                      <>
                        <Key className="h-3.5 w-3.5" />
                        Sign In with TeraBox
                      </>
                    )}
                  </Button>
                  {isLoggingIn && (
                    <Button
                      variant="ghost"
                      size="sm"
                      className="h-8 px-2.5 text-xs text-muted-foreground hover:text-foreground"
                      onClick={onCancelLogin}
                    >
                      <X className="h-3.5 w-3.5 mr-1" /> Cancel
                    </Button>
                  )}
                </div>
              </div>

              <div className="space-y-1.5">
                <label
                  htmlFor="settings-terabox-cookie"
                  className="font-medium text-xs text-foreground flex items-center gap-1.5"
                >
                  <Key className="h-3.5 w-3.5 text-primary" aria-hidden="true" /> Personal TeraBox Session Cookie (<code className="text-xs font-mono">ndus</code>)
                </label>
                <div className="flex items-center gap-2">
                  <div className="relative flex-1">
                    <Input
                      id="settings-terabox-cookie"
                      value={teraboxCookie}
                      onChange={(e) => onTeraboxCookieChange(e.target.value)}
                      placeholder="ndus=Yxxxxxx... or raw token"
                      className="font-mono text-xs h-9 pr-8"
                    />
                    {teraboxCookie && (
                      <button
                        onClick={() => onTeraboxCookieChange("")}
                        aria-label="Clear cookie value"
                        className="absolute right-2 top-2.5 text-muted-foreground hover:text-foreground"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>
                  {!isAndroid && (
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-9 px-3 text-xs shrink-0"
                      onClick={async () => {
                        try {
                          const text = await readClipboardText();
                          if (text) {
                            const m =
                              text.match(/(?:^|;\s*)ndus=([^;\s]+)/) ||
                              text.match(/^([A-Za-z0-9_-]{20,})$/);
                            onTeraboxCookieChange(m ? m[1] || m[0] : text.trim());
                          }
                        } catch (e) {
                          console.error("Clipboard read error:", e);
                        }
                      }}
                    >
                      <Clipboard className="h-3.5 w-3.5 mr-1" /> Paste
                    </Button>
                  )}
                </div>
                <p className="text-[11px] text-muted-foreground leading-relaxed">
                  Optional: provides authenticated access, bypasses guest throttles, and downloads private folders directly.
                </p>
              </div>

              <div className="p-3.5 bg-muted/30 rounded-xl text-xs text-muted-foreground space-y-2.5 border border-border/60">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 font-semibold text-foreground text-xs">
                    <Smartphone className="h-4 w-4 text-primary shrink-0" />
                    <span>Android & Mobile Extraction Guide</span>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    className="h-7 text-xs px-2.5 font-medium shrink-0"
                    onClick={() => {
                      const snippet = `javascript:(function(){var m=document.cookie.match(/(?:^|;\\s*)ndus=([^;]+)/);if(m&&m[1]){prompt('Copy your TeraBox ndus cookie:',m[1].trim());}else{alert('ndus is HttpOnly on this domain. Use Kiwi Browser + Cookie-Editor extension to copy it.');}})();void(0);`;
                      navigator.clipboard.writeText(snippet);
                      setCopiedBookmarklet(true);
                      setTimeout(() => setCopiedBookmarklet(false), 3000);
                    }}
                  >
                    {copiedBookmarklet ? (
                      <Check className="h-3.5 w-3.5 mr-1 text-emerald-400" />
                    ) : (
                      <Bookmark className="h-3.5 w-3.5 mr-1 text-primary" />
                    )}
                    {copiedBookmarklet ? "Copied Script!" : "Copy Helper Bookmarklet"}
                  </Button>
                </div>
                <p className="text-[11px] leading-relaxed">
                  TeraBox marks <code className="font-mono text-primary">ndus</code> as <strong>HttpOnly</strong> on most domains. On Android, install <strong>Kiwi Browser</strong> + <strong>Cookie-Editor</strong>, sign in to <strong>terabox.app</strong>, copy the <code className="font-mono text-primary">ndus</code> value, and paste it above.
                </p>
              </div>
            </div>
          )}

          {activeTab === "logs" && (
            <div
              role="tabpanel"
              id="panel-logs"
              aria-labelledby="tab-logs"
              tabIndex={0}
              className="flex-1 min-h-0 flex flex-col focus:outline-none animate-in fade-in duration-150"
            >
              <LogViewer className="flex-1 min-h-0" />
            </div>
          )}

          {activeTab === "about" && (
            <div
              role="tabpanel"
              id="panel-about"
              aria-labelledby="tab-about"
              tabIndex={0}
              className="space-y-4 py-1 focus:outline-none animate-in fade-in duration-150"
            >
              <div className="flex items-center gap-3 p-3 bg-muted/20 border border-border/60 rounded-xl">
                <img src="/logo.svg" alt="Teralace" className="w-10 h-10 object-contain drop-shadow-sm" />
                <div>
                  <h3 className="font-bold text-sm text-foreground">Teralace</h3>
                  <p className="text-[11px] text-muted-foreground">
                    Fast, resilient multiplatform TeraBox downloader
                  </p>
                  <p className="text-[10px] text-primary font-mono font-medium mt-0.5">
                    Version {currentAppVersion} (GPL-3.0)
                  </p>
                </div>
              </div>

              <div className="space-y-3 text-[11px] text-muted-foreground leading-relaxed">
                <p>
                  Built with <strong>Tauri v2</strong>, <strong>Rust</strong>, and <strong>React 18</strong> with an embedded multi-stream HTTP range downloader engine.
                </p>
                <div className="flex items-center gap-2 pt-0.5">
                  <a
                    href="https://github.com/LoLyeah/teralace"
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-primary hover:underline font-medium"
                  >
                    GitHub Repository <ExternalLink className="h-3 w-3" />
                  </a>
                  <span>•</span>
                  <a
                    href="https://github.com/LoLyeah/teralace/releases"
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-primary hover:underline font-medium"
                  >
                    Release Notes <ExternalLink className="h-3 w-3" />
                  </a>
                </div>

                <div className="p-3 bg-muted/30 border border-border/70 rounded-xl space-y-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <div>
                      <h4 className="text-xs font-semibold text-foreground flex items-center gap-1.5">
                        <Sparkles className="h-3.5 w-3.5 text-primary" /> Update Checker
                      </h4>
                      <p className="text-[10px] text-muted-foreground mt-0.5">
                        Check for newly published releases on GitHub.
                      </p>
                    </div>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={onCheckForUpdates}
                      disabled={isCheckingUpdate}
                      className="h-7 text-xs px-2.5 gap-1.5 border-border/70 shrink-0"
                    >
                      {isCheckingUpdate ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <RefreshCw className="h-3 w-3" />
                      )}
                      {isCheckingUpdate ? "Checking..." : "Check for Updates"}
                    </Button>
                  </div>

                  {updateResult && (
                    <div
                      className={cn(
                        "p-2.5 rounded-lg border text-xs animate-in fade-in duration-200",
                        updateResult.update_available
                          ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-400"
                          : "bg-primary/5 border-primary/20 text-foreground"
                      )}
                    >
                      {updateResult.update_available ? (
                        <div className="space-y-1.5">
                          <div className="flex items-center justify-between gap-2 flex-wrap">
                            <span className="font-semibold text-emerald-400 flex items-center gap-1.5">
                              <CheckCircle2 className="h-4 w-4 shrink-0" /> Update available: v
                              {updateResult.latest_version}
                            </span>
                            <Button
                              variant="default"
                              size="sm"
                              className="h-6 text-[10px] px-2.5 bg-emerald-600 hover:bg-emerald-500 text-white font-medium gap-1"
                              onClick={() => {
                                openUrl(updateResult.release_url).catch(() =>
                                  window.open(updateResult.release_url, "_blank")
                                );
                              }}
                            >
                              View Release <ExternalLink className="h-2.5 w-2.5" />
                            </Button>
                          </div>
                          {updateResult.release_name && (
                            <p className="text-[11px] font-medium text-foreground">
                              {updateResult.release_name}
                            </p>
                          )}
                          {updateResult.release_notes && (
                            <p className="text-[10px] text-muted-foreground line-clamp-3 whitespace-pre-line font-mono bg-background/50 p-2 rounded">
                              {updateResult.release_notes}
                            </p>
                          )}
                        </div>
                      ) : (
                        <div className="flex items-center gap-2 text-muted-foreground">
                          <CheckCircle2 className="h-4 w-4 text-emerald-500 shrink-0" />
                          <span>
                            You are running the latest version of Teralace (v{updateResult.current_version}).
                          </span>
                        </div>
                      )}
                    </div>
                  )}

                  {updateError && (
                    <div className="p-2 rounded-lg border border-destructive/30 bg-destructive/10 text-destructive text-xs flex items-center gap-2 animate-in fade-in duration-200">
                      <AlertCircle className="h-3.5 w-3.5 shrink-0" />
                      <span className="truncate">Failed to check updates: {updateError}</span>
                    </div>
                  )}
                </div>
              </div>
            </div>
          )}
        </div>

        <div className="flex justify-between items-center p-3.5 px-4 sm:px-5 pb-[calc(0.875rem+var(--sab))] border-t border-border/60 bg-muted/20 gap-2 shrink-0">
          <Button
            variant="outline"
            size="sm"
            className="h-9 px-3 text-xs text-destructive hover:bg-destructive/10 hover:text-destructive border-destructive/30 hover:border-destructive flex items-center gap-1.5 transition-colors"
            onClick={onQuitApp}
            title="Completely terminate Teralace"
          >
            <Power className="h-3.5 w-3.5" />
            <span>Quit App</span>
          </Button>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" className="h-9 px-3.5" onClick={onCancel}>
              Cancel
            </Button>
            <Button size="sm" className="h-9 px-4" onClick={onSave}>
              Save Changes
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
}
