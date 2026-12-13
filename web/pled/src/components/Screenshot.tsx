/** A real screenshot: files live in public/shots, `width`/`height` are the file's pixels. */
export type Shot = { src: string; width: number; height: number; alt: string; caption?: string };

/**
 * A screenshot that is a plain link to its file. Without JS the link opens the image;
 * `client.ts` upgrades `a[data-zoom]` to a lightbox. Width and height reserve the space.
 */
export function Screenshot({ shot, eager = false, className = "" }: { shot: Shot; eager?: boolean; className?: string }) {
  return (
    <a href={shot.src} data-zoom className={`zoom block rounded-[3px] ${className}`}>
      <img
        src={shot.src}
        width={shot.width}
        height={shot.height}
        alt={shot.alt}
        decoding="async"
        loading={eager ? "eager" : "lazy"}
        className="block h-auto w-full rounded-[3px] border border-line"
      />
    </a>
  );
}
