import { useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Columns2, Download, Gauge, Play, Rows2, Save, Sparkles, Wand2 } from "lucide-react";
import { api, isTauri, onSseEvent, pickSavePath } from "../lib/ipc";
import { useStore } from "../store";
import {
  joinUrlQuery,
  splitUrlQuery,
  type AssertionRule,
  type AuthIR,
  type BodyIR,
  type CompareOp,
  type MultipartItem,
  type RequestIR,
  type ResponseSnapshot,
  type SseEvent,
  type VariableExtractor,
} from "../types";
import { CodeViewer } from "./CodeViewer";
import { KvEditor } from "./KvEditor";
import { CodeDrawer } from "./CodeDrawer";
import { JwtTokens } from "./JwtBadge";
import { QuickDiagnoseDrawer } from "./QuickDiagnoseDrawer";

const methods = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
const subTabs = ["Params", "Headers", "Body", "Auth", "Assertions", "Extract", "Settings"] as const;
type SubTab = (typeof subTabs)[number];

const ops: CompareOp[] = ["eq", "noteq", "gt", "lt", "gte", "lte", "contains", "exists"];

const modKey = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";

interface Props {
  request: RequestIR;
  tabId: string;
  onChange: (next: RequestIR) => void;
}

interface DiffEntry {
  kind: "added" | "removed" | "changed";
  key: string;
  base?: string;
  current?: string;
}

/** 返回结构化差异；字符串表示无法比较的错误说明。 */
function jsonDiffEntries(base: string, current: string): DiffEntry[] | string {
  try {
    const a = JSON.parse(base) as unknown;
    const b = JSON.parse(current) as unknown;
    const flat = (value: unknown, prefix = ""): Record<string, string> => {
      const out: Record<string, string> = {};
      if (value && typeof value === "object" && !Array.isArray(value)) {
        for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
          Object.assign(out, flat(child, prefix ? `${prefix}.${key}` : key));
        }
      } else if (Array.isArray(value)) {
        value.forEach((child, i) => Object.assign(out, flat(child, `${prefix}[${i}]`)));
      } else {
        out[prefix] = String(value);
      }
      return out;
    };
    const fa = flat(a);
    const fb = flat(b);
    const entries: DiffEntry[] = [];
    for (const key of new Set([...Object.keys(fa), ...Object.keys(fb)])) {
      if (!(key in fa)) entries.push({ kind: "added", key, current: fb[key] });
      else if (!(key in fb)) entries.push({ kind: "removed", key, base: fa[key] });
      else if (fa[key] !== fb[key]) entries.push({ kind: "changed", key, base: fa[key], current: fb[key] });
    }
    return entries;
  } catch {
    return "基准或当前响应不是合法 JSON，无法 Diff";
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
}

function statusPillClass(status: number): string {
  if (!status) return "s-err";
  if (status < 300) return "s-2xx";
  if (status < 400) return "s-3xx";
  if (status < 500) return "s-4xx";
  return "s-5xx";
}

export function Debugger({ request, tabId, onChange }: Props) {
  const toast = useStore((s) => s.toast);
  const response = useStore((s) => s.responses[request.id]);
  const setResponse = useStore((s) => s.setResponse);
  const baseline = useStore((s) => s.baselines[request.id]);
  const setBaseline = useStore((s) => s.setBaseline);
  const envId = useStore((s) => s.environments.active_id);
  const [subTab, setSubTab] = useState<SubTab>("Params");
  const [view, setView] = useState("Pretty");
  const [sse, setSse] = useState<SseEvent[]>([]);
  const sseUnlisten = useRef<(() => void) | null>(null);
  const streamId = useRef("");
  const [sending, setSending] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [drawerPaste, setDrawerPaste] = useState(false);
  const [pasteText, setPasteText] = useState("");
  const [diagUrl, setDiagUrl] = useState<string | null>(null);
  const [splitOrientation, setSplitOrientation] = useState<"vertical" | "horizontal">("vertical");
  const [splitRatio, setSplitRatio] = useState(0.42);
  const [splitDragging, setSplitDragging] = useState(false);
  const splitRef = useRef<HTMLDivElement>(null);
  const urlMirrorRef = useRef<HTMLDivElement>(null);

  const patch = (partial: Partial<RequestIR>) => onChange({ ...request, ...partial });

  // URL 与 Params 实时双向同步：IR 中 url 始终只保留基础地址，查询参数存入 query 表格。
  const displayUrl = joinUrlQuery(request.url, request.query);
  const updateUrl = (text: string) => {
    const { base, items } = splitUrlQuery(text);
    patch({ url: base, query: items });
  };

  const environment = useStore((s) =>
    s.environments.environments.find((env) => env.id === s.environments.active_id),
  );
  const envMap = useMemo(
    () => Object.fromEntries((environment?.variables ?? []).map((v) => [v.key, v.value])),
    [environment],
  );
  const variablesInUrl = useMemo(() => {
    const tokens = displayUrl.match(/\{\{[^{}]+\}\}/g) ?? [];
    return [...new Set(tokens)];
  }, [displayUrl]);
  const resolveVariable = (token: string): string => {
    const name = token.slice(2, -2).trim();
    if (name.startsWith("$")) return "（发送时动态生成）";
    const value = envMap[name];
    if (value === undefined) return "（未定义）";
    return value;
  };

  const commonHeaders = [
    "Accept", "Accept-Encoding", "Authorization", "Cache-Control", "Content-Type",
    "Cookie", "Host", "Origin", "Referer", "User-Agent", "X-Request-Id", "X-Trace-Id",
  ];

  const send = async () => {
    setSending(true);
    try {
      // 单次请求即可判定是否 SSE：普通响应一次返回，SSE 立即返回元信息并逐帧推送。
      const result = await api.sendSse(request, envId || null);
      setResponse(result.response);
      setSse([]);
      if (sseUnlisten.current) {
        sseUnlisten.current();
        sseUnlisten.current = null;
      }

      if (result.is_stream) {
        streamId.current = result.stream_id;
        setView("SSE");
        const received: SseEvent[] = [];
        const unlisten = await onSseEvent((payload) => {
          if (payload.stream_id !== streamId.current) return;
          received.push(payload.event);
          setSse([...received]);
          setResponse({ ...result.response, body: received.map((event) => event.data).join("\n\n") });
        });
        sseUnlisten.current = unlisten;
        toast("SSE 流式连接已建立，事件将逐条实时追加", "ok");
      } else {
        streamId.current = "";
        toast(
          result.response.error ? result.response.error : `HTTP ${result.response.status} · ${result.response.duration_ms}ms`,
          result.response.error ? "error" : "ok",
        );
      }
    } catch (err) {
      toast(String(err), "error");
    } finally {
      setSending(false);
    }
  };

  useEffect(() => () => {
    sseUnlisten.current?.();
  }, []);

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
        event.preventDefault();
        void send();
      }
      if ((event.ctrlKey || event.metaKey) && event.shiftKey && event.key.toLowerCase() === "v") {
        event.preventDefault();
        void navigator.clipboard.readText().then(setPasteText).catch(() => undefined);
        setDrawerPaste(true);
        setDrawer(true);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  });

  // 命令面板「从剪贴板导入请求」通过全局事件打开智能粘贴抽屉。
  useEffect(() => {
    const handler = (event: Event) => {
      const text = (event as CustomEvent<string>).detail;
      if (typeof text !== "string") return;
      setPasteText(text);
      setDrawerPaste(true);
      setDrawer(true);
      toast("已从剪贴板导入代码片段，正在解析…", "info");
    };
    window.addEventListener("apiforge:smart-paste", handler);
    return () => window.removeEventListener("apiforge:smart-paste", handler);
  }, [toast]);

  const startSplitDrag = (event: React.MouseEvent) => {
    event.preventDefault();
    const rect = splitRef.current?.getBoundingClientRect();
    if (!rect) return;
    setSplitDragging(true);
    const move = (e: MouseEvent) => {
      const ratio = splitOrientation === "vertical"
        ? (e.clientY - rect.top) / rect.height
        : (e.clientX - rect.left) / rect.width;
      setSplitRatio(Math.min(0.78, Math.max(0.18, ratio)));
    };
    const up = () => {
      setSplitDragging(false);
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  };

  const formatBody = () => {
    if (request.body.type === "Json") {
      try {
        patch({ body: { type: "Json", data: JSON.stringify(JSON.parse(request.body.data), null, 2) } });
        toast("JSON 已格式化", "ok");
      } catch {
        toast("JSON 格式错误，无法格式化", "error");
      }
    } else {
      toast("当前 Body 无需格式化", "info");
    }
  };

  const bodyKind = request.body.type;
  const auth = request.auth;
  const diff = useMemo(
    () => (baseline && response ? jsonDiffEntries(baseline, response.body) : null),
    [baseline, response],
  );

  const subTabCounts: Partial<Record<SubTab, number>> = {
    Params: request.query.length,
    Headers: request.headers.length,
    Assertions: request.assertions.length,
    Extract: request.extractors.length,
  };

  const assertionRows = request.assertions.map((rule, index) => (
    <div className="row mb-1" key={index}>
      <select
        value={rule.type}
        onChange={(e) => {
          const type = e.target.value as AssertionRule["type"];
          const next: Record<string, AssertionRule> = {
            StatusCode: { type: "StatusCode", expected: 200 },
            JsonPath: { type: "JsonPath", path: "$.data", op: "eq", expected: "" },
            DurationMs: { type: "DurationMs", op: "lt", expected: 1000 },
            JsonSchema: { type: "JsonSchema", schema: '{"type":"object"}' },
            BodyContains: { type: "BodyContains", text: "" },
            Regex: { type: "Regex", pattern: "" },
            Header: { type: "Header", name: "Content-Type", op: "contains", expected: "" },
          };
          const rules = [...request.assertions];
          rules[index] = next[type];
          patch({ assertions: rules });
        }}
      >
        {["StatusCode", "JsonPath", "DurationMs", "BodyContains", "Regex", "JsonSchema", "Header"].map((type) => (
          <option key={type} value={type}>{type}</option>
        ))}
      </select>
      {rule.type === "StatusCode" && (
        <input className="w-24" type="number" value={rule.expected} onChange={(e) => {
          const rules = [...request.assertions];
          rules[index] = { ...rule, expected: Number(e.target.value) };
          patch({ assertions: rules });
        }} />
      )}
      {rule.type === "JsonPath" && (
        <>
          <input className="grow mono" value={rule.path} placeholder="$.data.id" onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, path: e.target.value };
            patch({ assertions: rules });
          }} />
          <select value={rule.op} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, op: e.target.value as CompareOp };
            patch({ assertions: rules });
          }}>
            {ops.map((op) => <option key={op} value={op}>{op}</option>)}
          </select>
          {rule.op !== "exists" && (
            <input className="w-32 mono" value={rule.expected ?? ""} onChange={(e) => {
              const rules = [...request.assertions];
              rules[index] = { ...rule, expected: e.target.value };
              patch({ assertions: rules });
            }} />
          )}
        </>
      )}
      {rule.type === "DurationMs" && (
        <>
          <select value={rule.op} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, op: e.target.value as CompareOp };
            patch({ assertions: rules });
          }}>{ops.map((op) => <option key={op} value={op}>{op}</option>)}</select>
          <input className="w-28" type="number" value={rule.expected} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, expected: Number(e.target.value) };
            patch({ assertions: rules });
          }} />
        </>
      )}
      {rule.type === "JsonSchema" && (
        <textarea
          className="grow mono"
          style={{ height: 70 }}
          value={rule.schema}
          placeholder='{"type":"object","required":["code"]}'
          onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { type: "JsonSchema", schema: e.target.value };
            patch({ assertions: rules });
          }}
        />
      )}
      {rule.type === "BodyContains" && (
        <input className="grow mono" value={rule.text} onChange={(e) => {
          const rules = [...request.assertions];
          rules[index] = { ...rule, text: e.target.value };
          patch({ assertions: rules });
        }} />
      )}
      {rule.type === "Regex" && (
        <input className="grow mono" value={rule.pattern} onChange={(e) => {
          const rules = [...request.assertions];
          rules[index] = { ...rule, pattern: e.target.value };
          patch({ assertions: rules });
        }} />
      )}
      {rule.type === "Header" && (
        <>
          <input className="w-36 mono" value={rule.name} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, name: e.target.value };
            patch({ assertions: rules });
          }} />
          <select value={rule.op} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, op: e.target.value as CompareOp };
            patch({ assertions: rules });
          }}>{ops.map((op) => <option key={op} value={op}>{op}</option>)}</select>
          <input className="w-32 mono" value={rule.expected ?? ""} onChange={(e) => {
            const rules = [...request.assertions];
            rules[index] = { ...rule, expected: e.target.value };
            patch({ assertions: rules });
          }} />
        </>
      )}
      <button className="icon-btn" title="删除断言" onClick={() => patch({ assertions: request.assertions.filter((_, i) => i !== index) })}>
        删除
      </button>
    </div>
  ));

  const extractorRows = request.extractors.map((item, index) => (
    <div className="row mb-1" key={index}>
      <select value={item.source} onChange={(e) => {
        const source = e.target.value as VariableExtractor["source"];
        const next: Record<string, VariableExtractor> = {
          JsonPath: { source: "JsonPath", name: "var", path: "$.id", default: null },
          Header: { source: "Header", name: "var", header: "X-Token", default: null },
          Body: { source: "Body", name: "var" },
        };
        const list = [...request.extractors];
        list[index] = next[source];
        patch({ extractors: list });
      }}>
        <option value="JsonPath">JsonPath</option>
        <option value="Header">Header</option>
        <option value="Body">Body</option>
      </select>
      <input className="w-32 mono" value={item.name} onChange={(e) => {
        const list = [...request.extractors];
        list[index] = { ...item, name: e.target.value } as VariableExtractor;
        patch({ extractors: list });
      }} />
      {item.source === "JsonPath" && (
        <input className="grow mono" value={item.path} onChange={(e) => {
          const list = [...request.extractors];
          list[index] = { ...item, path: e.target.value };
          patch({ extractors: list });
        }} />
      )}
      {item.source === "Header" && (
        <input className="grow mono" value={item.header} onChange={(e) => {
          const list = [...request.extractors];
          list[index] = { ...item, header: e.target.value };
          patch({ extractors: list });
        }} />
      )}
      {item.source !== "Body" && (
        <input className="w-28 mono" placeholder="默认值" value={item.default ?? ""} onChange={(e) => {
          const list = [...request.extractors];
          list[index] = { ...item, default: e.target.value };
          patch({ extractors: list });
        }} />
      )}
      <button onClick={() => patch({ extractors: request.extractors.filter((_, i) => i !== index) })}>删除</button>
    </div>
  ));

  const renderBody = () => {
    const body = request.body;
    switch (body.type) {
      case "None":
        return <div className="muted p-2">当前请求无 Body。</div>;
      case "Json":
        return (
          <div className="flex flex-col gap-2">
            <div className="row">
              <button onClick={() => {
                try {
                  patch({ body: { type: "Json", data: JSON.stringify(JSON.parse(body.data), null, 2) } });
                } catch {
                  toast("JSON 格式错误，无法格式化", "error");
                }
              }}>格式化 JSON</button>
            </div>
            <CodeViewer
              value={body.data}
              contentType="application/json"
              readOnly={false}
              height="320px"
              onChange={(value) => patch({ body: { type: "Json", data: value } })}
            />
          </div>
        );
      case "Raw":
        return (
          <div className="flex flex-col gap-2">
            <input
              placeholder="Content-Type"
              value={body.data.content_type}
              onChange={(e) => patch({
                body: { type: "Raw", data: { ...body.data, content_type: e.target.value } },
              })}
            />
            <CodeViewer
              value={body.data.content}
              contentType={body.data.content_type}
              readOnly={false}
              height="320px"
              onChange={(value) => patch({
                body: { type: "Raw", data: { ...body.data, content: value } },
              })}
            />
          </div>
        );
      case "FormUrlEncoded":
        return <KvEditor items={body.data} onChange={(items) => patch({ body: { type: "FormUrlEncoded", data: items } })} />;
      case "Multipart": {
        const items = body.data;
        const update = (next: MultipartItem[]) => patch({ body: { type: "Multipart", data: next } });
        return (
          <div>
            <table className="table">
              <thead>
                <tr><th style={{ width: 30 }}></th><th>Key</th><th style={{ width: 90 }}>类型</th><th>Value / 文件</th><th style={{ width: 36 }}></th></tr>
              </thead>
              <tbody>
                {items.map((item, index) => (
                  <tr key={index}>
                    <td><input type="checkbox" checked={item.enabled} onChange={(e) => update(items.map((it, i) => (i === index ? { ...it, enabled: e.target.checked } : it)))} /></td>
                    <td><input className="w-full mono" value={item.key} onChange={(e) => update(items.map((it, i) => (i === index ? { ...it, key: e.target.value } : it)))} /></td>
                    <td>
                      <select value={item.is_file ? "file" : "text"} onChange={(e) => update(items.map((it, i) => (i === index ? { ...it, is_file: e.target.value === "file" } : it)))}>
                        <option value="text">文本</option>
                        <option value="file">文件</option>
                      </select>
                    </td>
                    <td>
                      <div className="row">
                        <input className="grow mono" value={item.value} onChange={(e) => update(items.map((it, i) => (i === index ? { ...it, value: e.target.value } : it)))} />
                        {item.is_file && (
                          <button onClick={async () => {
                            if (!isTauri()) { toast("浏览器预览模式无法选择文件", "error"); return; }
                            try {
                              const path = await open({ multiple: false, title: "选择要上传的文件" });
                              if (typeof path === "string") {
                                update(items.map((it, i) => (i === index ? { ...it, value: path } : it)));
                              }
                            } catch (err) { toast(String(err), "error"); }
                          }}>选择文件</button>
                        )}
                      </div>
                    </td>
                    <td><button onClick={() => update(items.filter((_, i) => i !== index))}>×</button></td>
                  </tr>
                ))}
              </tbody>
            </table>
            <button className="mt-2" onClick={() => update([...items, { key: "", value: "", enabled: true, is_file: false, content_type: null, filename: null }])}>+ 添加字段</button>
          </div>
        );
      }
      case "Binary":
        return (
          <input
            className="w-full mono"
            value={body.data}
            placeholder="本地文件路径"
            onChange={(e) => patch({ body: { type: "Binary", data: e.target.value } })}
          />
        );
    }
  };

  const renderAuth = () => (
    <div className="flex flex-col gap-2">
      <select
        className="w-52"
        value={auth.type}
        onChange={(e) => {
          const type = e.target.value as AuthIR["type"];
          const next: Record<string, AuthIR> = {
            None: { type: "None" },
            Bearer: { type: "Bearer", token: "" },
            Basic: { type: "Basic", username: "", password: "" },
            ApiKey: { type: "ApiKey", key: "", value: "", add_to: "header" },
          };
          patch({ auth: next[type] });
        }}
      >
        <option value="None">None</option>
        <option value="Bearer">Bearer Token</option>
        <option value="Basic">Basic Auth</option>
        <option value="ApiKey">API Key</option>
      </select>
      {auth.type === "Bearer" && (
        <>
          <input className="mono" placeholder="Token（支持 {{var}}）" value={auth.token} onChange={(e) => patch({ auth: { ...auth, token: e.target.value } })} />
          <JwtTokens values={[auth.token]} />
        </>
      )}
      {auth.type === "Basic" && (
        <div className="row">
          <input className="mono" placeholder="Username" value={auth.username} onChange={(e) => patch({ auth: { ...auth, username: e.target.value } })} />
          <input className="mono" type="password" placeholder="Password" value={auth.password} onChange={(e) => patch({ auth: { ...auth, password: e.target.value } })} />
        </div>
      )}
      {auth.type === "ApiKey" && (
        <div className="row">
          <input className="mono" placeholder="Key" value={auth.key} onChange={(e) => patch({ auth: { ...auth, key: e.target.value } })} />
          <input className="mono" placeholder="Value" value={auth.value} onChange={(e) => patch({ auth: { ...auth, value: e.target.value } })} />
          <select value={auth.add_to} onChange={(e) => patch({ auth: { ...auth, add_to: e.target.value } })}>
            <option value="header">Header</option>
            <option value="query">Query</option>
          </select>
        </div>
      )}
    </div>
  );

  const renderSubTab = () => {
    switch (subTab) {
      case "Params":
        return <KvEditor items={request.query} onChange={(query) => patch({ query })} placeholderKey="Query 参数" />;
      case "Headers":
        return (
          <div>
            <KvEditor items={request.headers} onChange={(headers) => patch({ headers })} placeholderKey="Header 名称" suggestions={commonHeaders} />
            <JwtTokens values={request.headers.map((header) => header.value)} />
          </div>
        );
      case "Body":
        return (
          <div>
            <div className="row gap-1 mb-2 flex-wrap">
              {(["None", "Json", "Raw", "FormUrlEncoded", "Multipart", "Binary"] as BodyIR["type"][]).map((kind) => (
                <button key={kind} className={bodyKind === kind ? "btn-primary" : ""} onClick={() => {
                  const next: Record<string, BodyIR> = {
                    None: { type: "None" },
                    Json: { type: "Json", data: "{}" },
                    Raw: { type: "Raw", data: { content: "", content_type: "text/plain" } },
                    FormUrlEncoded: { type: "FormUrlEncoded", data: [] },
                    Multipart: { type: "Multipart", data: [] },
                    Binary: { type: "Binary", data: "" },
                  };
                  patch({ body: next[kind] });
                }}>{kind}</button>
              ))}
            </div>
            {renderBody()}
          </div>
        );
      case "Auth":
        return renderAuth();
      case "Assertions":
        return (
          <div>
            {assertionRows}
            <button onClick={() => patch({ assertions: [...request.assertions, { type: "StatusCode", expected: 200 }] })}>添加断言</button>
          </div>
        );
      case "Extract":
        return (
          <div>
            {extractorRows}
            <button onClick={() => patch({ extractors: [...request.extractors, { source: "JsonPath", name: "var", path: "$.id", default: null }] })}>添加提取器</button>
          </div>
        );
      case "Settings":
        return (
          <div className="row flex-wrap gap-3">
            <label>超时(ms) <input className="w-28" type="number" value={request.options.timeout_ms} onChange={(e) => patch({ options: { ...request.options, timeout_ms: Number(e.target.value) } })} /></label>
            <label><input type="checkbox" checked={request.options.follow_redirects} onChange={(e) => patch({ options: { ...request.options, follow_redirects: e.target.checked } })} /> 跟随重定向</label>
            <label><input type="checkbox" checked={request.options.verify_ssl} onChange={(e) => patch({ options: { ...request.options, verify_ssl: e.target.checked } })} /> 校验 SSL</label>
            <label>代理 <input className="w-56 mono" placeholder="http://127.0.0.1:8888" value={request.options.proxy_url ?? ""} onChange={(e) => patch({ options: { ...request.options, proxy_url: e.target.value } })} /></label>
          </div>
        );
    }
  };

  const renderResponse = () => {
    if (!response) {
      return (
        <div className="empty-state">
          <div className="empty-card">
            <div className="flex items-center gap-2.5">
              <div className="brand-mark">A</div>
              <div>
                <div className="font-semibold text-[13px] text-[var(--text-strong)]">准备就绪</div>
                <div className="muted text-[11px]">发送请求后，这里会显示响应体、Headers、Cookies 与 Diff。</div>
              </div>
            </div>
            <div className="mt-3 border-t border-edge pt-2">
              <div className="empty-row"><kbd className="kbd">{modKey} + Enter</kbd> 发送当前请求</div>
              <div className="empty-row"><kbd className="kbd">{modKey} + V</kbd> 在地址栏粘贴 cURL / fetch / Python 自动填表</div>
              <div className="empty-row"><kbd className="kbd">{modKey} + K</kbd> 打开全局命令面板</div>
            </div>
          </div>
        </div>
      );
    }
    const isSse = response.content_type.toLowerCase().includes("text/event-stream");
    const views = ["Pretty", "Raw", "Headers", "Cookies", ...(isSse ? ["SSE"] : []), "Diff"];
    return (
      <div className="flex flex-col h-full">
        <div className="response-bar">
          <span className={`status-pill ${statusPillClass(response.status)}`}>
            {response.status || "ERR"} {response.status_text}
          </span>
          <span className="muted mono text-[10.5px]">{response.duration_ms} ms</span>
          <span className="muted mono text-[10.5px]">{formatBytes(response.size_bytes)}</span>
          <div className="grow" />
          {views.map((item) => (
            <button key={item} className={`seg ${view === item ? "active" : ""}`} onClick={() => setView(item)}>{item}</button>
          ))}
          {response.body.length > 5 * 1024 * 1024 && (
            <button className="row" title="完整响应超过 5MB，导出到文件避免界面卡顿"
              onClick={async () => {
                const path = await pickSavePath(`${request.name || "response"}.txt`, ["txt", "json"]);
                if (!path) return;
                try {
                  await api.writeTextFile(path, response.body);
                  toast("响应已保存到文件", "ok");
                } catch (err) { toast(String(err), "error"); }
              }}>
              <Download size={12} />保存响应
            </button>
          )}
          <button onClick={() => { setBaseline(request.id, response.body); toast("已设为基准快照", "ok"); }}>设为基准</button>
        </div>
        <div className="grow scroll p-2">
          {response.error && (
            <div className="mb-2">
              <pre className="text-bad whitespace-pre-wrap mb-1">{response.error}</pre>
              <button className="btn-primary" onClick={() => setDiagUrl(response.url)}>
                一键诊断此地址
              </button>
            </div>
          )}
          {view === "Pretty" && (
            <div>
              <JwtTokens values={[response.body]} />
              <CodeViewer value={tryPretty(response.body)} contentType={response.content_type} height="calc(100vh - 320px)" />
            </div>
          )}
          {view === "Raw" && <pre className="mono whitespace-pre-wrap">{response.body}</pre>}
          {view === "Headers" && <KvEditor items={response.headers} onChange={() => {}} />}
          {view === "Cookies" && <KvEditor items={response.cookies} onChange={() => {}} />}
          {view === "SSE" && (
            <div className="flex flex-col gap-2">
              {sse.map((event, i) => (
                <div key={i} className="border border-edge rounded p-2">
                  <div className="muted">{event.event ?? "message"} {event.id ?? ""}</div>
                  <pre className="mono whitespace-pre-wrap">{event.data}</pre>
                </div>
              ))}
              <button onClick={() => navigator.clipboard.writeText(sse.map((e) => e.data).join("\n"))}>合并文本并复制</button>
            </div>
          )}
          {view === "Diff" && (
            typeof diff === "string" ? (
              <pre className="mono whitespace-pre-wrap">{diff}</pre>
            ) : diff === null ? (
              <div className="muted">请先设置基准快照</div>
            ) : diff.length === 0 ? (
              <div className="text-ok">无差异</div>
            ) : (
              <div className="grid grid-cols-2 gap-2">
                <div className="border border-edge rounded overflow-hidden">
                  <div className="px-2 py-1 border-b border-edge muted bg-panel2">基准快照</div>
                  <div className="p-2 mono text-[11px] whitespace-pre-wrap">
                    {diff.filter((e) => e.kind !== "added").map((e, i) => (
                      <div key={i} className={e.kind === "removed" ? "text-bad" : "text-warn"}>
                        {e.kind === "removed" ? "-" : "~"} {e.key}: {e.base}
                      </div>
                    ))}
                  </div>
                </div>
                <div className="border border-edge rounded overflow-hidden">
                  <div className="px-2 py-1 border-b border-edge muted bg-panel2">当前响应</div>
                  <div className="p-2 mono text-[11px] whitespace-pre-wrap">
                    {diff.filter((e) => e.kind !== "removed").map((e, i) => (
                      <div key={i} className={e.kind === "added" ? "text-ok" : "text-warn"}>
                        {e.kind === "added" ? "+" : "~"} {e.key}: {e.current}
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            )
          )}
        </div>
      </div>
    );
  };

  const urlParts = displayUrl.split(/(\{\{[^{}]+\}\})/g);

  return (
    <div className="h-full flex flex-col relative">
      <div className="request-bar">
        <div className="url-shell">
          <select
            className={`method-select method-${request.method}`}
            value={request.method}
            onChange={(e) => patch({ method: e.target.value })}
          >
            {methods.map((method) => <option key={method} value={method}>{method}</option>)}
          </select>
          <div className="url-field">
            <div className="url-mirror" ref={urlMirrorRef} aria-hidden>
              {urlParts.map((part, index) =>
                part.startsWith("{{")
                  ? <span key={index} className="url-var">{part}</span>
                  : <span key={index}>{part}</span>,
              )}
            </div>
            <input
              className="url-input mono"
              value={displayUrl}
              placeholder="https://api.example.com/path?id={{var}}"
              spellCheck={false}
              onChange={(e) => updateUrl(e.target.value)}
              onScroll={(e) => {
                if (urlMirrorRef.current) urlMirrorRef.current.scrollLeft = e.currentTarget.scrollLeft;
              }}
              onPaste={(e) => {
                const text = e.clipboardData.getData("text");
                if (text.trim().startsWith("curl ") || text.trim().startsWith("fetch(") || /^(GET|POST|PUT|DELETE)\s+\/\S*\s+HTTP\//.test(text)) {
                  e.preventDefault();
                  setPasteText(text);
                  setDrawerPaste(true);
                  setDrawer(true);
                  toast("已识别代码片段，正在解析…", "info");
                }
              }}
            />
          </div>
          <button className={`btn-primary send-btn ${sending ? "sending" : ""}`} onClick={send} disabled={sending}>
            <Play size={13} />{sending ? "发送中" : "发送"}<kbd>{modKey} ↵</kbd>
          </button>
        </div>
        <button className="icon-btn" data-tip="智能粘贴 / 代码互转" onClick={() => { setDrawerPaste(false); setDrawer(true); }}>
          <Sparkles size={14} />
        </button>
        <button className="icon-btn" data-tip="保存到集合" onClick={async () => {
          try {
            await api.saveCollectionItem(request, "");
            toast("已保存到集合", "ok");
          } catch (err) { toast(String(err), "error"); }
        }}><Save size={14} /></button>
        <button className="icon-btn" data-tip="格式化 Body" onClick={formatBody}><Wand2 size={14} /></button>
        <button className="icon-btn" data-tip="发送到压测" onClick={() => {
          window.dispatchEvent(new CustomEvent("apiforge:send-to-bench", { detail: request }));
        }}><Gauge size={14} /></button>
      </div>

      {variablesInUrl.length > 0 && (
        <div className="row flex-wrap px-3 py-1 border-b border-edge text-[10.5px] gap-2 select-text bg-panel">
          {variablesInUrl.map((token) => (
            <span key={token} className="px-2 py-0.5 rounded-md bg-panel2 border border-edge" title="发送时解析值">
              <span className="mono text-accent2">{token}</span>
              <span className="muted"> = </span>
              <span className="mono">{resolveVariable(token)}</span>
            </span>
          ))}
        </div>
      )}

      <div className="subtabs">
        {subTabs.map((item) => {
          const count = subTabCounts[item] ?? 0;
          return (
            <button key={item} className={`subtab ${subTab === item ? "active" : ""}`} onClick={() => setSubTab(item)}>
              {item}
              {count > 0 && <span className="subtab-count">{count}</span>}
            </button>
          );
        })}
        <div className="grow" />
        <button
          className="icon-btn my-1"
          title={splitOrientation === "vertical" ? "切换为左右分栏" : "切换为上下分栏"}
          onClick={() => setSplitOrientation(splitOrientation === "vertical" ? "horizontal" : "vertical")}
        >
          {splitOrientation === "vertical" ? <Columns2 size={13} /> : <Rows2 size={13} />}
        </button>
      </div>

      <div ref={splitRef} className={`grow min-h-0 flex ${splitOrientation === "vertical" ? "flex-col" : "flex-row"}`}>
        <div
          className="request-pane min-h-0 min-w-0"
          style={{ flex: `0 0 ${splitRatio * 100}%` }}
        >
          <div className="p-2">{renderSubTab()}</div>
        </div>
        <div
          className={`split-divider ${splitDragging ? "dragging" : ""} ${splitOrientation === "horizontal" ? "horizontal" : ""}`}
          onMouseDown={startSplitDrag}
        />
        <div className="response-pane grow min-h-0 min-w-0">
          {renderResponse()}
        </div>
      </div>

      {drawer && (
        <CodeDrawer
          request={request}
          onSync={(ir) => onChange({ ...ir, id: request.id })}
          onClose={() => setDrawer(false)}
          initialMode={drawerPaste ? "paste" : "generate"}
          initialPaste={pasteText}
        />
      )}

      {diagUrl && <QuickDiagnoseDrawer url={diagUrl} onClose={() => setDiagUrl(null)} />}
    </div>
  );
}

function tryPretty(body: string): string {
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return body;
  }
}
