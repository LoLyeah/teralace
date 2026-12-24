import assert from "node:assert/strict";
import { describe, it } from "node:test";
import worker from "../cloudflare-worker/worker.js";

describe("cloudflare-worker", () => {
  it("responds to /health with status online", async () => {
    const res = await worker.fetch(new Request("https://worker.example.dev/health"), {});
    assert.equal(res.status, 200);
    const body = await res.json();
    assert.equal(body.ok, true);
    assert.equal(body.status, "online");
  });

  it("enforces optional AUTH_TOKEN", async () => {
    const res = await worker.fetch(
      new Request("https://worker.example.dev/?url=https://terabox.app/s/1abcdefghijk"),
      { AUTH_TOKEN: "secret123" }
    );
    assert.equal(res.status, 401);
  });

  it("auto-paginates upstream pages, deduplicates fs_id, and preserves share metadata", async () => {
    const origFetch = globalThis.fetch;
    const requestedPages: string[] = [];

    globalThis.fetch = (async (input: string | URL | Request) => {
      const u = new URL(typeof input === "string" ? input : input.toString());
      const page = u.searchParams.get("page") || "1";
      requestedPages.push(page);

      if (page === "1") {
        const items = Array.from({ length: 2 }, (_, i) => ({
          fs_id: i + 1,
          server_filename: `file_${i + 1}.mp4`,
          size: 100 + i,
          isdir: 0,
          path: `/file_${i + 1}.mp4`,
          dlink: `https://cdn.example/${i + 1}`,
        }));
        return new Response(
          JSON.stringify({
            errno: 0,
            shareid: 999,
            uk: 888,
            sign: "sig-xyz",
            timestamp: 1700000000,
            total: 3,
            has_more: 1,
            list: items,
          }),
          { status: 200 }
        );
      }

      return new Response(
        JSON.stringify({
          errno: 0,
          has_more: 0,
          list: [
            // Duplicate fs_id 2 should be deduplicated
            { fs_id: 2, server_filename: "file_2.mp4", size: 101, isdir: 0, path: "/file_2.mp4" },
            { fs_id: 3, server_filename: "file_3.mp4", size: 102, isdir: 0, path: "/file_3.mp4" },
          ],
        }),
        { status: 200 }
      );
    }) as typeof fetch;

    try {
      const res = await worker.fetch(
        new Request(
          "https://worker.example.dev/?url=https://terabox.app/s/1abcdefghijk&num=2"
        ),
        {}
      );
      assert.equal(res.status, 200);
      const body = await res.json();
      assert.equal(body.ok, true);
      assert.equal(body.shareid, 999);
      assert.equal(body.uk, 888);
      assert.equal(body.sign, "sig-xyz");
      assert.equal(body.timestamp, 1700000000);
      assert.equal(body.surl, "1abcdefghijk");
      assert.equal(body.has_more, false);
      assert.equal(body.files.length, 3);
      assert.deepEqual(requestedPages, ["1", "2"]);
    } finally {
      globalThis.fetch = origFetch;
    }
  });

  it("supports explicit single-page queries without auto-paginating", async () => {
    const origFetch = globalThis.fetch;
    let calls = 0;

    globalThis.fetch = (async () => {
      calls++;
      return new Response(
        JSON.stringify({
          errno: 0,
          shareid: 10,
          uk: 20,
          sign: "s",
          timestamp: 30,
          has_more: true,
          list: [{ fs_id: 101, server_filename: "p2.bin", size: 50, isdir: 0 }],
        }),
        { status: 200 }
      );
    }) as typeof fetch;

    try {
      const res = await worker.fetch(
        new Request(
          "https://worker.example.dev/?url=https://terabox.app/s/1abcdefghijk&page=2&num=1"
        ),
        {}
      );
      const body = await res.json();
      assert.equal(calls, 1);
      assert.equal(body.page, 2);
      assert.equal(body.has_more, true);
      assert.equal(body.files[0].fs_id, "101");
    } finally {
      globalThis.fetch = origFetch;
    }
  });
});
