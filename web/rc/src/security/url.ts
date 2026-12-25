/**
 * Strict URL sanitizer for untrusted markdown links.
 * Allows only `https:`, `http:`, and `mailto:` URLs; rejects `javascript:`, `data:`,
 * `vbscript:`, control-character bypasses, protocol-relative URLs, and arbitrary schemes.
 */
export function sanitizeHref(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;

  // Reject ASCII control characters or embedded whitespace used to obfuscate schemes.
  if (/[\u0000-\u001f\u007f]/.test(trimmed)) return null;
  if (/^[\s]*[a-z][a-z0-9+.-]*\s*:/i.test(trimmed)) {
    const schemeMatch = trimmed.match(/^([a-z][a-z0-9+.-]*):/i);
    if (!schemeMatch) return null;
    const scheme = schemeMatch[1].toLowerCase();
    if (scheme === "mailto") {
      return /^mailto:[^\s<>"]+$/i.test(trimmed) ? trimmed : null;
    }
    if (scheme !== "http" && scheme !== "https") {
      return null;
    }
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
      return parsed.href;
    } catch {
      return null;
    }
  }

  return null;
}
