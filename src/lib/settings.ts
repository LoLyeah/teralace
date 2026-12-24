import { getAppSettings, saveAppSettings } from "./api";
import type { ApiEndpointConfig, AppSettings as BackendAppSettings } from "./types";

export const DEFAULT_MAX_CONCURRENT = 2;

export interface AppSettings {
  downloadDir: string;
  downloadMode: number;
  maxConcurrent: number;
  maxOverallDownloadLimitKbPerSec: number;
  maxDownloadLimitKbPerSec: number;
  apiEndpoints: ApiEndpointConfig[];
  teraboxCookie: string;
  preserveFolderStructure: boolean;
  indexsubtitleApiKey?: string;
}

export const DEFAULT_ENDPOINTS: ApiEndpointConfig[] = [
  {
    id: "default-teralace",
    name: "Teralace Cloudflare Resolver",
    url: "https://teralace.secretrizqi.workers.dev/",
    token: null,
    enabled: true,
  },
  {
    id: "default-ntm",
    name: "NTM TeraBox API",
    url: "https://api-free.ntmterabox.me/",
    token: null,
    enabled: true,
  },
  {
    id: "default-fast",
    name: "Fast Tera API",
    url: "https://terabox-api.saiyanprojects.com/",
    token: null,
    enabled: true,
  },
];

export const DEFAULT_SETTINGS: AppSettings = {
  downloadDir: "",
  downloadMode: 2,
  maxConcurrent: DEFAULT_MAX_CONCURRENT,
  maxOverallDownloadLimitKbPerSec: 0,
  maxDownloadLimitKbPerSec: 0,
  apiEndpoints: DEFAULT_ENDPOINTS,
  teraboxCookie: "",
  preserveFolderStructure: true,
  indexsubtitleApiKey: "",
};

let lastBackendSettings: BackendAppSettings | null = null;

function fromBackend(s: BackendAppSettings): AppSettings {
  return {
    downloadDir: s.download_dir || "",
    downloadMode: s.download_mode || 2,
    maxConcurrent: s.max_concurrent > 0 ? s.max_concurrent : DEFAULT_MAX_CONCURRENT,
    maxOverallDownloadLimitKbPerSec: s.max_overall_download_limit_kb_per_sec || 0,
    maxDownloadLimitKbPerSec: s.max_download_limit_kb_per_sec || 0,
    apiEndpoints:
      Array.isArray(s.api_endpoints) && s.api_endpoints.length > 0
        ? s.api_endpoints
        : DEFAULT_ENDPOINTS,
    teraboxCookie: s.terabox_cookie || "",
    preserveFolderStructure:
      typeof s.preserve_folder_structure === "boolean" ? s.preserve_folder_structure : true,
    indexsubtitleApiKey: s.indexsubtitle_api_key || "",
  };
}

function toBackend(settings: AppSettings, base: BackendAppSettings | null): BackendAppSettings {
  return {
    download_dir: settings.downloadDir,
    download_mode: settings.downloadMode,
    max_connections: base?.max_connections ?? 8,
    split_count: base?.split_count ?? 8,
    min_split_size: base?.min_split_size ?? "1M",
    user_agent:
      base?.user_agent ?? "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
    theme: base?.theme ?? "system",
    max_overall_download_limit_kb_per_sec: settings.maxOverallDownloadLimitKbPerSec,
    max_download_limit_kb_per_sec: settings.maxDownloadLimitKbPerSec,
    api_endpoints: settings.apiEndpoints,
    terabox_cookie: settings.teraboxCookie.trim() ? settings.teraboxCookie.trim() : null,
    max_concurrent: settings.maxConcurrent > 0 ? settings.maxConcurrent : DEFAULT_MAX_CONCURRENT,
    preserve_folder_structure: settings.preserveFolderStructure,
    indexsubtitle_api_key: settings.indexsubtitleApiKey?.trim()
      ? settings.indexsubtitleApiKey.trim()
      : null,
  };
}

/** Loads settings from the single canonical Rust backend store. */
export async function loadSettings(): Promise<AppSettings> {
  try {
    const backend = await getAppSettings();
    lastBackendSettings = backend;
    return fromBackend(backend);
  } catch (e) {
    console.error("Failed to load settings:", e);
    return DEFAULT_SETTINGS;
  }
}

/** Persists settings via the single canonical Rust backend store. */
export async function saveSettings(settings: AppSettings): Promise<void> {
  try {
    const payload = toBackend(settings, lastBackendSettings);
    await saveAppSettings(payload);
    lastBackendSettings = payload;
  } catch (e) {
    console.error("Failed to save settings:", e);
  }
}
