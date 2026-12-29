import { describe, expect, it } from "vitest";
import { MAX_FILES_PER_MESSAGE, MAX_UPLOAD_BYTES } from "../protocol/types";
import { planUploadQueue, removeSentUploads } from "./uploadHelpers";

function fakeFile(name: string, size: number): File {
  return { name, size } as File;
}

describe("planUploadQueue", () => {
  it("enforces MAX_FILES_PER_MESSAGE across existing and incoming files", () => {
    const incoming = Array.from({ length: 6 }, (_, i) => fakeFile(`img_${i}.png`, 1024));
    const plan = planUploadQueue(MAX_FILES_PER_MESSAGE - 2, incoming);
    expect(plan.accepted.map((f) => f.name)).toEqual(["img_0.png", "img_1.png"]);
    expect(plan.rejectedOverLimit.map((f) => f.name)).toEqual([
      "img_2.png",
      "img_3.png",
      "img_4.png",
      "img_5.png",
    ]);
    expect(plan.rejectedTooLarge).toEqual([]);
  });

  it("rejects files over MAX_UPLOAD_BYTES without consuming attachment slots", () => {
    const incoming = [
      fakeFile("huge.png", MAX_UPLOAD_BYTES + 1),
      fakeFile("ok_1.png", 100),
      fakeFile("ok_2.png", MAX_UPLOAD_BYTES),
      fakeFile("over_limit.png", 100),
    ];
    const plan = planUploadQueue(MAX_FILES_PER_MESSAGE - 2, incoming);
    expect(plan.rejectedTooLarge.map((f) => f.name)).toEqual(["huge.png"]);
    expect(plan.accepted.map((f) => f.name)).toEqual(["ok_1.png", "ok_2.png"]);
    expect(plan.rejectedOverLimit.map((f) => f.name)).toEqual(["over_limit.png"]);
  });
});

describe("removeSentUploads", () => {
  it("removes only sent upload IDs and preserves in-flight, late-done, and error items", () => {
    const current = [
      { id: "sent_1", status: "done" },
      { id: "late_done", status: "done" },
      { id: "in_flight", status: "uploading" },
      { id: "failed", status: "error" },
    ];
    const next = removeSentUploads(current, new Set(["sent_1"]));
    expect(next.map((u) => u.id)).toEqual(["late_done", "in_flight", "failed"]);
  });
});
