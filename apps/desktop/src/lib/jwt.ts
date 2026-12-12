// 纯前端 JWT 解码与过期倒计时（零后端负担）。

export interface DecodedJwt {
  header: Record<string, unknown>;
  payload: Record<string, unknown>;
  signature: string;
  expiresAt?: number;
}

function base64UrlDecode(input: string): string {
  const normalized = input.replace(/-/g, "+").replace(/_/g, "/");
  const padded = normalized + "=".repeat((4 - (normalized.length % 4)) % 4);
  const binary = atob(padded);
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

export function isJwt(value: string): boolean {
  return /^eyJ[\w-]*\.[\w-]+\.[\w-]*$/.test(value.trim());
}

export function decodeJwt(token: string): DecodedJwt | null {
  const parts = token.trim().split(".");
  if (parts.length < 2) return null;
  try {
    const header = JSON.parse(base64UrlDecode(parts[0])) as Record<string, unknown>;
    const payload = JSON.parse(base64UrlDecode(parts[1])) as Record<string, unknown>;
    const exp = typeof payload.exp === "number" ? payload.exp : undefined;
    return { header, payload, signature: parts[2] ?? "", expiresAt: exp };
  } catch {
    return null;
  }
}

export function extractJwts(text: string): string[] {
  const matches = text.match(/eyJ[\w-]*\.[\w-]+\.[\w-]*/g) ?? [];
  return [...new Set(matches)].filter((token) => decodeJwt(token) !== null);
}

export function formatExpiry(expiresAt: number | undefined, now = Date.now()): string {
  if (!expiresAt) return "无过期时间（exp 缺失）";
  const remainingMs = expiresAt * 1000 - now;
  if (remainingMs <= 0) {
    const passed = Math.abs(remainingMs);
    const hours = Math.floor(passed / 3_600_000);
    return hours >= 24 ? `已过期 ${Math.floor(hours / 24)} 天` : `已过期 ${Math.max(1, Math.floor(hours))} 小时`;
  }
  const minutes = Math.floor(remainingMs / 60_000);
  if (minutes < 60) return `剩余 ${Math.max(1, minutes)} 分钟`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `剩余 ${hours} 小时 ${minutes % 60} 分钟`;
  return `剩余 ${Math.floor(hours / 24)} 天 ${hours % 24} 小时`;
}
