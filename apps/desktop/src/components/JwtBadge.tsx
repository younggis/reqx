import { useEffect, useReducer } from "react";
import { decodeJwt, extractJwts, formatExpiry, isJwt } from "../lib/jwt";

function useMinuteTick() {
  const [, force] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const timer = setInterval(force, 30_000);
    return () => clearInterval(timer);
  }, [force]);
}

/** 悬停展示 JWT Header/Payload 与过期倒计时。 */
export function JwtBadge({ token }: { token: string }) {
  useMinuteTick();
  if (!isJwt(token)) return null;
  const decoded = decodeJwt(token);
  if (!decoded) return null;
  const expired = decoded.expiresAt ? decoded.expiresAt * 1000 <= Date.now() : false;
  return (
    <span className="relative group inline-block">
      <span
        className={`mono text-[11px] cursor-help border-b border-dotted ${expired ? "text-bad" : "text-accent"}`}
        title="悬停查看 JWT 解码"
      >
        JWT {token.slice(0, 14)}…{token.slice(-6)}
      </span>
      <div className="hidden group-hover:block absolute z-40 left-0 top-full mt-1 w-[380px] panel-card p-2 shadow-pop">
        <div className="muted text-[10px] mb-0.5">Header</div>
        <pre className="mono text-[10px] whitespace-pre-wrap max-h-24 overflow-auto">{JSON.stringify(decoded.header, null, 2)}</pre>
        <div className="muted text-[10px] mt-1 mb-0.5">Payload</div>
        <pre className="mono text-[10px] whitespace-pre-wrap max-h-44 overflow-auto">{JSON.stringify(decoded.payload, null, 2)}</pre>
        <div className={`text-[11px] mt-1 ${expired ? "text-bad" : "text-ok"}`}>{formatExpiry(decoded.expiresAt)}</div>
      </div>
    </span>
  );
}

/** 从任意文本中提取所有 JWT 并展示。 */
export function JwtTokens({ values, empty }: { values: string[]; empty?: boolean }) {
  const tokens = [...new Set(values.flatMap((value) => extractJwts(value)))];
  if (tokens.length === 0) return empty ? <span className="muted text-[11px]">未检测到 JWT</span> : null;
  return (
    <div className="row flex-wrap gap-2 py-1">
      <span className="muted text-[11px]">JWT：</span>
      {tokens.map((token) => <JwtBadge key={token} token={token} />)}
    </div>
  );
}
