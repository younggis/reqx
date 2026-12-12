import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Download, FileJson, Play, RotateCw, Square, Trash2 } from "lucide-react";
import { api, isTauri, pickSavePath } from "../lib/ipc";
import { newRequestTab, useStore } from "../store";
import { CodeViewer } from "./CodeViewer";
import type { CapturedExchange, CodegenTarget, MapLocalRule } from "../types";

interface Menu {
  x: number;
  y: number;
  item: CapturedExchange;
}

export function Proxy() {
  const toast = useStore((s) => s.toast);
  const status = useStore((s) => s.proxyStatus);
  const setStatus = useStore((s) => s.setProxyStatus);
  const port = useStore((s) => s.proxyPort);
  const setPort = useStore((s) => s.setProxyPort);
  const filter = useStore((s) => s.proxyFilter);
  const setFilter = useStore((s) => s.setProxyFilter);
  const captures = useStore((s) => s.captures);
  const setCaptures = useStore((s) => s.setCaptures);
  const openTab = useStore((s) => s.openTab);
  const [selected, setSelected] = useState<CapturedExchange | null>(null);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [rules, setRules] = useState<MapLocalRule[]>([]);
  const [newRule, setNewRule] = useState({ pattern: "", body: "{}" });
  const [showRules, setShowRules] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const previewOnly = !isTauri();

  const refresh = async () => {
    if (previewOnly) {
      return;
    }
    const errors: string[] = [];
    try {
      setCaptures(await api.listCaptured(filter));
    } catch (err) {
      errors.push(`抓包列表加载失败: ${String(err)}`);
    }
    try {
      setRules(await api.listMapLocalRules());
    } catch (err) {
      errors.push(`Map Local 规则加载失败: ${String(err)}`);
    }
    setLoadError(errors.length ? errors.join("\n") : null);
  };

  useEffect(() => {
    void refresh();
  }, [filter]);

  const toggle = async () => {
    try {
      const next = await api.toggleProxy(!status.enabled, port);
      setStatus(next);
      toast(next.enabled ? `代理已监听 127.0.0.1:${port}` : "代理已关闭", "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const toRequest = async (item: CapturedExchange) => {
    const ir = await api.capturedToRequest(item);
    openTab(newRequestTab(ir));
    toast("已在调试器新 Tab 打开", "ok");
  };

  const copyCode = async (item: CapturedExchange, target: CodegenTarget) => {
    const ir = await api.capturedToRequest(item);
    const code = await api.generateCode(ir, target);
    await navigator.clipboard.writeText(code);
    toast(`已复制 ${target} 代码`, "ok");
  };

  return (
    <div className="h-full flex flex-col" onClick={() => setMenu(null)}>
      <div className="row p-2 border-b border-edge gap-2 flex-wrap">
        <strong>网络抓包 Proxy</strong>
        <span className={`badge ${status.enabled ? "badge-ok" : "badge-warn"}`}>
          {status.enabled ? `监听中 :${status.port}` : "未启动"}
        </span>
        <label>端口 <input className="w-20" type="number" value={port} onChange={(e) => setPort(Number(e.target.value))} /></label>
        <button className={status.enabled ? "btn-danger" : "btn-primary"} onClick={(e) => { e.stopPropagation(); void toggle(); }}>
          {status.enabled ? <Square size={13} className="inline mr-1" /> : <Play size={13} className="inline mr-1" />}
          {status.enabled ? "关闭抓包" : "开启抓包"}
        </button>
        <button onClick={(e) => { e.stopPropagation(); void refresh(); }}><RotateCw size={13} className="inline mr-1" />刷新</button>
        <button onClick={async (e) => {
          e.stopPropagation();
          try {
            await api.clearCaptured();
            setCaptures([]);
          } catch (err) { toast(String(err), "error"); }
        }}><Trash2 size={13} className="inline mr-1" />清空</button>
        <div className="grow" />
        <button onClick={(e) => { e.stopPropagation(); setShowRules(!showRules); }}>Map Local 规则 ({rules.length})</button>
        <button onClick={async (e) => {
          e.stopPropagation();
          const path = await pickSavePath("apiforge-ca.pem", ["pem"]);
          if (!path) return;
          try {
            const instructions = await api.exportCaCert(path);
            toast(instructions, "ok");
          } catch (err) { toast(String(err), "error"); }
        }}><Download size={13} className="inline mr-1" />导出 CA 证书</button>
      </div>

      <div className="row p-2 border-b border-edge gap-2 flex-wrap">
        <label className="row"><input type="checkbox" checked={filter.only_api} onChange={(e) => setFilter({ ...filter, only_api: e.target.checked })} />仅看 API</label>
        <input className="w-40" placeholder="域名" value={filter.domain ?? ""} onChange={(e) => setFilter({ ...filter, domain: e.target.value })} />
        <select value={filter.method ?? ""} onChange={(e) => setFilter({ ...filter, method: e.target.value })}>
          <option value="">全部 Method</option>
          {["GET", "POST", "PUT", "DELETE", "PATCH"].map((m) => <option key={m} value={m}>{m}</option>)}
        </select>
        <input className="w-20" type="number" placeholder="状态码" value={filter.status ?? ""} onChange={(e) => setFilter({ ...filter, status: e.target.value ? Number(e.target.value) : null })} />
        <input className="grow" placeholder="URL / 响应体关键字" value={filter.keyword ?? ""} onChange={(e) => setFilter({ ...filter, keyword: e.target.value })} />
        <span className="muted">{captures.length} 条</span>
      </div>

      {previewOnly && (
        <div className="m-2 px-3 py-2 rounded border border-edge bg-panel2 text-muted">
          浏览器预览模式：抓包功能需要 Tauri 桌面端（npm run tauri dev）。
        </div>
      )}

      {loadError && (
        <div className="m-2 px-3 py-2 rounded toast-error text-bad whitespace-pre-wrap">
          {loadError}
          <button className="ml-3" onClick={() => void refresh()}>重试</button>
        </div>
      )}

      {showRules && (
        <div className="p-2 border-b border-edge">
          <div className="row gap-2">
            <input className="grow" placeholder="URL 关键字" value={newRule.pattern} onChange={(e) => setNewRule({ ...newRule, pattern: e.target.value })} />
            <input className="grow" placeholder="本地 JSON 响应体" value={newRule.body} onChange={(e) => setNewRule({ ...newRule, body: e.target.value })} />
            <button title="从本地 JSON 文件载入响应体" onClick={async () => {
              if (!isTauri()) { toast("浏览器预览模式无法读取本地文件", "error"); return; }
              try {
                const path = await open({ multiple: false, title: "选择 JSON 文件", filters: [{ name: "JSON", extensions: ["json"] }] });
                if (typeof path === "string") {
                  setNewRule({ ...newRule, body: await api.readTextFile(path) });
                  toast("已载入 JSON 文件", "ok");
                }
              } catch (err) { toast(String(err), "error"); }
            }}><FileJson size={13} className="inline mr-1" />从文件</button>
            <button onClick={async () => {
              if (!newRule.pattern.trim()) return;
              try {
                await api.addMapLocalRule({
                  id: crypto.randomUUID(),
                  url_pattern: newRule.pattern,
                  body_json: newRule.body,
                  status: 200,
                  content_type: "application/json",
                  enabled: true,
                });
                setNewRule({ pattern: "", body: "{}" });
                await refresh();
                toast("Map Local 规则已添加", "ok");
              } catch (err) { toast(String(err), "error"); }
            }}>添加规则</button>
          </div>
          {rules.map((rule) => (
            <div key={rule.id} className="muted mono text-[11px]">{rule.url_pattern} → {rule.body_json.slice(0, 120)}</div>
          ))}
        </div>
      )}

      <div className="grow min-h-0 flex">
        <div className="w-[46%] border-r border-edge scroll">
          <table className="table">
            <thead><tr><th>Method</th><th>状态码</th><th>URL</th><th>耗时</th></tr></thead>
            <tbody>
              {captures.map((item) => (
                <tr
                  key={item.id}
                  className={`cursor-pointer ${selected?.id === item.id ? "bg-accent/20" : ""}`}
                  onClick={() => setSelected(item)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setSelected(item);
                    setMenu({ x: e.clientX, y: e.clientY, item });
                  }}
                >
                  <td className={`method method-${item.method}`}>{item.method}</td>
                  <td>{item.status || "-"}</td>
                  <td className="truncate max-w-[360px] mono">{item.url}</td>
                  <td>{item.duration_ms}ms</td>
                </tr>
              ))}
            </tbody>
          </table>
          {captures.length === 0 && <div className="muted p-4">开启抓包后，浏览器请求将实时出现在此处。右键可执行流转操作。</div>}
        </div>
        <div className="grow scroll p-2">
          {selected ? (
            <>
              <div className="row mb-2"><strong className="grow truncate mono">{selected.method} {selected.url}</strong></div>
              <div className="muted">请求头</div>
              <div className="mono text-[11px] mb-2">{selected.request_headers.map((h) => `${h.key}: ${h.value}`).join("\n")}</div>
              <div className="muted">请求体</div>
              <CodeViewer value={selected.request_body} contentType={selected.content_type} height="160px" />
              <div className="muted mt-2">响应体 {selected.body_truncated ? "（超大响应已省略）" : ""}</div>
              <CodeViewer value={selected.response_body} contentType={selected.content_type} height="320px" />
            </>
          ) : <div className="muted p-4">点击一条抓包记录查看完整 Request / Response。</div>}
        </div>
      </div>

      {menu && (
        <div
          className="fixed z-50 bg-panel border border-edge rounded shadow-xl py-1 w-52"
          style={{ left: menu.x, top: menu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          {[
            { label: "发送到调试器", action: () => void toRequest(menu.item) },
            { label: "添加到测试集合", action: async () => {
              const ir = await api.capturedToRequest(menu.item);
              await api.saveCollectionItem(ir, "");
              toast("已添加到集合", "ok");
            } },
            { label: "复制为 cURL", action: () => void copyCode(menu.item, "curl") },
            { label: "复制为 Python", action: () => void copyCode(menu.item, "python_requests") },
            { label: "复制为 JS fetch", action: () => void copyCode(menu.item, "js_fetch") },
            { label: "创建 Map Local 规则", action: () => {
              setShowRules(true);
              setNewRule({ pattern: menu.item.url.split("?")[0], body: menu.item.response_body || "{}" });
            } },
          ].map((entry) => (
            <button key={entry.label} className="block w-full text-left px-3 py-1 hover:bg-hover" onClick={() => {
              void entry.action();
              setMenu(null);
            }}>{entry.label}</button>
          ))}
        </div>
      )}
    </div>
  );
}
