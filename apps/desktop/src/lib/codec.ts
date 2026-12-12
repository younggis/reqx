// Base64 / URL / 时间戳 编解码工具（纯前端）。

export function base64Encode(input: string): string {
  const bytes = new TextEncoder().encode(input);
  let binary = "";
  bytes.forEach((b) => (binary += String.fromCharCode(b)));
  return btoa(binary);
}

export function base64Decode(input: string): string {
  const binary = atob(input.trim());
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

/** 时间戳（秒或毫秒）→ 本地时间字符串。 */
export function timestampToDate(input: string): string {
  const raw = Number(input.trim());
  if (!Number.isFinite(raw)) return "请输入数字时间戳";
  const ms = Math.abs(raw) < 1e12 ? raw * 1000 : raw;
  return new Date(ms).toLocaleString();
}

/** 日期字符串 → 秒/毫秒时间戳。 */
export function dateToTimestamp(input: string): string {
  const ms = Date.parse(input.trim());
  if (Number.isNaN(ms)) return "请输入可解析的日期，如 2026-01-01 08:00";
  return `${Math.floor(ms / 1000)} (秒) / ${ms} (毫秒)`;
}
