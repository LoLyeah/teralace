import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  buildPersistenceSignature,
  getParentDirectory,
  hydrateQueueItems,
  isForbiddenError,
  isRetriableDownloadError,
  toPersistedQueueItems,
  type QueueItem,
} from "../src/lib/queue-helpers.ts";

function makeItem(overrides: Partial<QueueItem> = {}): QueueItem {
  return {
    id: "fs-1",
    file: {
      is_dir: false,
      fs_id: "fs-1",
      name: "demo.mp4",
      file_type: "video",
      size: 1024,
      direct_link: "https://cdn.example.com/stale",
      path: "/Movies/demo.mp4",
    },
    status: "downloading",
    gid: "gid-1",
    progress: 25,
    speed: 500,
    downloaded: 256,
    total: 1024,
    params: {
      shareid: 10,
      uk: 20,
      sign: "sig",
      timestamp: 30,
      fs_id: "fs-1",
      mode: 2,
      direct_link: "https://cdn.example.com/stale",
      surl: "1ABC",
    },
    downloadDir: "/downloads",
    subpath: "Movies",
    filePath: "/downloads/Movies/demo.mp4",
    linkRetries: 0,
    ...overrides,
  };
}

describe("queue-helpers", () => {
  it("classifies 403 and transient download errors accurately", () => {
    assert.deepEqual(isRetriableDownloadError("HTTP 403 Forbidden: user not exists"), {
      is403: true,
      shouldRefetch: true,
    });
    assert.equal(isForbiddenError("error 31045"), true);
    assert.deepEqual(isRetriableDownloadError("Range request failed: timed out"), {
      is403: false,
      shouldRefetch: true,
    });
    assert.deepEqual(isRetriableDownloadError("Write error: disk full"), {
      is403: false,
      shouldRefetch: false,
    });
  });

  it("ignores byte/speed progress ticks in persistence signature", () => {
    const a = makeItem({ downloaded: 100, speed: 500, progress: 10 });
    const b = makeItem({ downloaded: 900, speed: 1200, progress: 88 });
    assert.equal(buildPersistenceSignature([a]), buildPersistenceSignature([b]));

    const paused = makeItem({ status: "paused" });
    assert.notEqual(buildPersistenceSignature([a]), buildPersistenceSignature([paused]));

    const completed = makeItem({ status: "completed" });
    assert.equal(buildPersistenceSignature([completed]), "");
  });

  it("persists active and paused items while stripping stale direct_link URLs", () => {
    const persisted = toPersistedQueueItems([
      makeItem({ id: "1", status: "downloading" }),
      makeItem({ id: "2", status: "paused" }),
      makeItem({ id: "3", status: "completed" }),
      makeItem({ id: "4", status: "cancelled" }),
    ]);

    assert.equal(persisted.length, 2);
    assert.equal(persisted[0].status, "pending");
    assert.equal(persisted[0].params.direct_link, undefined);
    assert.equal(persisted[1].status, "paused");

    const hydrated = hydrateQueueItems(persisted);
    assert.equal(hydrated.length, 2);
    assert.equal(hydrated[0].status, "pending");
    assert.equal(hydrated[1].status, "paused");
    assert.equal(hydrated[0].speed, 0);
    assert.equal(hydrated[0].params.surl, "1ABC");
  });

  it("extracts parent directory cleanly for Windows and POSIX paths", () => {
    assert.equal(
      getParentDirectory("C:\\Users\\Han\\Downloads\\Teralace\\movie.mp4"),
      "C:\\Users\\Han\\Downloads\\Teralace"
    );
    assert.equal(
      getParentDirectory("/storage/emulated/0/Download/Teralace/sub/clip.mkv"),
      "/storage/emulated/0/Download/Teralace/sub"
    );
    assert.equal(getParentDirectory("bare_filename.mp4"), undefined);
    assert.equal(getParentDirectory(undefined), undefined);
  });
});
