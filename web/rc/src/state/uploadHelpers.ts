import { MAX_FILES_PER_MESSAGE, MAX_UPLOAD_BYTES } from "../protocol/types";

export interface UploadQueuePlan {
  accepted: File[];
  rejectedTooLarge: File[];
  rejectedOverLimit: File[];
}

/**
 * Splits a batch of newly picked/dropped/pasted files into accepted uploads and
 * rejected files according to `MAX_UPLOAD_BYTES` and `MAX_FILES_PER_MESSAGE`.
 * Existing `uploading` and `done` items count toward the per-message cap;
 * dismissed or `error` items do not block new attachments.
 */
export function planUploadQueue(
  existingCount: number,
  incoming: readonly File[],
): UploadQueuePlan {
  const accepted: File[] = [];
  const rejectedTooLarge: File[] = [];
  const rejectedOverLimit: File[] = [];
  let slotsLeft = Math.max(0, MAX_FILES_PER_MESSAGE - existingCount);

  for (const file of incoming) {
    if (file.size > MAX_UPLOAD_BYTES) {
      rejectedTooLarge.push(file);
      continue;
    }
    if (slotsLeft <= 0) {
      rejectedOverLimit.push(file);
      continue;
    }
    accepted.push(file);
    slotsLeft -= 1;
  }

  return { accepted, rejectedTooLarge, rejectedOverLimit };
}

/**
 * Removes only uploads whose IDs were actually sent in the completed
 * `user_message` RPC, preserving in-flight uploads, uploads that finished
 * while the send was in flight, and undismissed error chips.
 */
export function removeSentUploads<T extends { id: string }>(
  current: readonly T[],
  sentIds: ReadonlySet<string>,
): T[] {
  if (sentIds.size === 0) return current.slice();
  return current.filter((item) => !sentIds.has(item.id));
}
