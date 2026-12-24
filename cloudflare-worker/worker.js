/**
 * TeraLace Cloudflare Worker - Self-Hostable TeraBox API Resolver
 *
 * Free, private, and high-performance serverless reverse proxy for TeraBox links.
 * Works seamlessly with TeraLace's Dynamic Round-Robin Balancer & API Pool.
 *
 * Supported Query Formats:
 *   GET  /?url=<terabox_link>[&path=<folder>][&page=1&num=100]
 *   GET  /api/get-info?url=<terabox_link>[&path=<folder>][&page=1&num=100]
 *   POST /api/get-info  (JSON body: { "url": "<terabox_link>", "path": "", "page": 1, "num": 100 })
 *   GET  /health
 */

const DEFAULT_PAGE_SIZE = 100;
const MAX_AUTO_PAGES = 10; // Safely within Cloudflare Workers free-tier subrequest limit

export default {
  async fetch(request, env) {
    // 1. Handle CORS Preflight
    if (request.method === "OPTIONS") {
      return new Response(null, {
        status: 204,
        headers: corsHeaders(),
      });
    }

    const url = new URL(request.url);

    // 2. Health Check Endpoint
    if (url.pathname === "/health" || (url.pathname === "/" && !url.searchParams.has("url"))) {
      return jsonResponse({
        ok: true,
        name: "TeraLace Cloudflare Resolver",
        status: "online",
        version: "1.1.0",
        message: "Self-hosted TeraLace API worker is active. Pass ?url=<terabox_share_url> to resolve files.",
        has_worker_cookie: !!env.TERABOX_COOKIE,
      });
    }

    // 3. Optional Authentication
    const requiredAuth = env.AUTH_TOKEN;
    if (requiredAuth) {
      const providedAuth =
        url.searchParams.get("authkey") ||
        request.headers.get("Authorization")?.replace(/^Bearer\s+/i, "");
      if (providedAuth !== requiredAuth) {
        return jsonResponse(
          { ok: false, status: "error", message: "Unauthorized: Invalid or missing authkey" },
          401
        );
      }
    }

    // 4. Extract Parameters (query string or JSON POST body)
    let bodyParams = {};
    if (request.method === "POST") {
      try {
        bodyParams = (await request.json()) || {};
      } catch {
        bodyParams = {};
      }
    }

    const targetUrl = url.searchParams.get("url") || bodyParams.url;
    if (!targetUrl) {
      return jsonResponse(
        { ok: false, status: "error", message: "Missing required 'url' parameter" },
        400
      );
    }

    // 5. Extract surl key from URL
    const surlMatch = targetUrl.match(/(?:surl=|\/s\/|share\/init\?surl=)([A-Za-z0-9_-]+)/);
    if (!surlMatch) {
      return jsonResponse(
        { ok: false, status: "error", message: "Could not extract TeraBox surl identifier from URL" },
        400
      );
    }

    let surl = surlMatch[1];
    if (surl.startsWith("1")) {
      surl = surl.substring(1);
    }

    // Optional folder path & pagination parameters
    const pathParam = url.searchParams.get("path") ?? bodyParams.path ?? "";
    const explicitPageRaw = url.searchParams.get("page") ?? bodyParams.page;
    const hasExplicitPage = explicitPageRaw !== null && explicitPageRaw !== undefined && explicitPageRaw !== "";
    const startPage = hasExplicitPage ? Math.max(1, parseInt(explicitPageRaw, 10) || 1) : 1;
    const numRaw = url.searchParams.get("num") ?? bodyParams.num;
    const pageSize = Math.min(100, Math.max(1, parseInt(numRaw, 10) || DEFAULT_PAGE_SIZE));

    // 6. Resolve Session Cookie (Worker Environment Variable or User Query)
    const sessionCookie = url.searchParams.get("cookie") || env.TERABOX_COOKIE || "";
    const cookieHeader = sessionCookie
      ? sessionCookie.includes("=")
        ? sessionCookie
        : `ndus=${sessionCookie.trim()}`
      : "";

    const userAgent =
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

    const headers = {
      "User-Agent": userAgent,
      Accept: "application/json, text/plain, */*",
      "Accept-Language": "en-US,en;q=0.9",
      Referer: `https://www.terabox.app/sharing/link?surl=${surl}`,
    };
    if (cookieHeader) {
      headers["Cookie"] = cookieHeader;
    }

    try {
      const files = [];
      const seenIds = new Set();
      let shareid = 0;
      let uk = 0;
      let sign = "";
      let timestamp = 0;
      let upstreamTotal = 0;
      let hasMore = false;
      let page = startPage;
      const maxPages = hasExplicitPage ? 1 : MAX_AUTO_PAGES;

      for (let i = 0; i < maxPages; i++) {
        const tbApiUrl = new URL("https://www.terabox.app/share/list");
        tbApiUrl.searchParams.set("app_id", "250528");
        tbApiUrl.searchParams.set("shorturl", surl);
        tbApiUrl.searchParams.set("page", String(page));
        tbApiUrl.searchParams.set("num", String(pageSize));
        if (pathParam && pathParam !== "/") {
          tbApiUrl.searchParams.set("dir", pathParam);
        } else {
          tbApiUrl.searchParams.set("root", "1");
        }

        const tbResp = await fetch(tbApiUrl.toString(), {
          method: "GET",
          headers,
        });

        if (!tbResp.ok) {
          if (i === 0) {
            return jsonResponse(
              {
                ok: false,
                status: "error",
                message: `TeraBox upstream returned HTTP ${tbResp.status}`,
              },
              tbResp.status
            );
          }
          hasMore = true;
          break;
        }

        const tbData = await tbResp.json();

        if (tbData.errno && tbData.errno !== 0) {
          if (i === 0) {
            return jsonResponse({
              ok: false,
              status: "error",
              errno: tbData.errno,
              message: tbData.errmsg || `TeraBox API returned errno ${tbData.errno}`,
            });
          }
          hasMore = true;
          break;
        }

        if (!shareid) shareid = parseIntOrZero(tbData.shareid ?? tbData.share_id ?? tbData.primaryid);
        if (!uk) uk = parseIntOrZero(tbData.uk ?? tbData.share_uk);
        if (!sign && typeof (tbData.sign ?? tbData.share_sign) === "string") {
          sign = tbData.sign ?? tbData.share_sign;
        }
        if (!timestamp) timestamp = parseIntOrZero(tbData.timestamp ?? tbData.ctime);
        if (!upstreamTotal) upstreamTotal = parseIntOrZero(tbData.total);

        const rawList = Array.isArray(tbData.list) ? tbData.list : [];
        let added = 0;
        for (let idx = 0; idx < rawList.length; idx++) {
          const item = rawList[idx];
          const fsId = String(item.fs_id ?? `${page}_${idx + 1}`);
          const dedupeKey = item.fs_id !== undefined ? fsId : `${item.path || ""}|${item.server_filename || ""}|${item.size || 0}`;
          if (seenIds.has(dedupeKey)) {
            continue;
          }
          seenIds.add(dedupeKey);
          added++;

          const isDir = item.isdir === 1 || item.isdir === "1" || item.isdir === true;
          const size = typeof item.size === "number" ? item.size : parseInt(item.size || "0", 10);

          files.push({
            fs_id: fsId,
            file_name: item.server_filename || `file_${files.length + 1}`,
            filename: item.server_filename || `file_${files.length + 1}`,
            size: Number.isNaN(size) ? 0 : size,
            size_readable: formatBytes(Number.isNaN(size) ? 0 : size),
            is_dir: isDir,
            path: item.path || "",
            thumb: item.thumbs?.url3 || item.thumbs?.url2 || item.thumbs?.url1 || null,
            download_url: item.dlink || null,
            direct_link: item.dlink || null,
            category: item.category !== undefined ? String(item.category) : undefined,
            create_time: item.server_ctime || item.server_mtime || undefined,
          });
        }

        const explicitHasMore =
          tbData.has_more === true ||
          tbData.has_more === 1 ||
          tbData.has_more === "1" ||
          tbData.has_more === "true";
        const pageHasMore =
          tbData.has_more !== undefined ? explicitHasMore : rawList.length >= pageSize;

        if (rawList.length === 0 || !pageHasMore || rawList.length < pageSize || added === 0) {
          hasMore = false;
          break;
        }

        hasMore = true;
        page++;
      }

      return jsonResponse({
        ok: true,
        status: "success",
        shareid,
        uk,
        sign,
        timestamp,
        surl: `1${surl}`,
        page: startPage,
        num: pageSize,
        has_more: hasMore,
        total: upstreamTotal || files.length,
        files,
      });
    } catch (err) {
      return jsonResponse(
        {
          ok: false,
          status: "error",
          message: `Worker exception: ${err.message || String(err)}`,
        },
        500
      );
    }
  },
};

function parseIntOrZero(value) {
  if (typeof value === "number" && Number.isFinite(value)) return Math.trunc(value);
  if (typeof value === "string") {
    const parsed = parseInt(value, 10);
    return Number.isFinite(parsed) ? parsed : 0;
  }
  return 0;
}

function formatBytes(bytes) {
  if (!bytes || bytes === 0) return "0 B";
  const k = 1024;
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + " " + sizes[i];
}

function corsHeaders() {
  return {
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
    "Access-Control-Allow-Headers": "Content-Type, Authorization, X-Requested-With",
    "Access-Control-Max-Age": "86400",
  };
}

function jsonResponse(data, status = 200) {
  return new Response(JSON.stringify(data, null, 2), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      ...corsHeaders(),
    },
  });
}
