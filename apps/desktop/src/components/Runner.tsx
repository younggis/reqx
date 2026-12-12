import { useState } from "react";
import { Play, RotateCcw, Square, X } from "lucide-react";
import { api } from "../lib/ipc";
import { useStore } from "../store";
import { fromStored, type TestItemResult } from "../types";
import { CodeViewer } from "./CodeViewer";

export function Runner() {
  const toast = useStore((s) => s.toast);
  const collection = useStore((s) => s.collection);
  const runConfig = useStore((s) => s.runConfig);
  const setRunConfig = useStore((s) => s.setRunConfig);
  const selectedIds = useStore((s) => s.selectedIds);
  const setSelectedIds = useStore((s) => s.setSelectedIds);
  const results = useStore((s) => s.runResults);
  const summary = useStore((s) => s.runSummary);
  const runId = useStore((s) => s.runId);
  const setRunId = useStore((s) => s.setRunId);
  const [detail, setDetail] = useState<TestItemResult | null>(null);

  const start = async (ids?: string[]) => {
    const targets = ids ?? selectedIds;
    if (targets.length === 0) {
      toast("请先勾选要执行的接口", "error");
      return;
    }
    try {
      const id = await api.startTestRun(targets, runConfig);
      setRunId(id);
      useStore.setState({ runResults: [], runSummary: null });
      toast(`测试任务 ${id} 已启动`, "ok");
    } catch (err) {
      toast(String(err), "error");
    }
  };

  const toggle = (id: string) => {
    setSelectedIds(
      selectedIds.includes(id) ? selectedIds.filter((item) => item !== id) : [...selectedIds, id],
    );
  };

  const passed = summary?.passed ?? results.filter((r) => r.passed).length;
  const failed = summary?.failed ?? results.filter((r) => !r.passed && !r.skipped).length;
  const skipped = summary?.skipped ?? results.filter((r) => r.skipped).length;
  const total = summary?.total ?? collection.requests.length;
  const passRate = total ? (passed / total) * 100 : 0;

  const requestIdsInFolder = (folderId: string): string[] => {
    const folderIds = new Set<string>([folderId]);
    let changed = true;
    while (changed) {
      changed = false;
      for (const folder of collection.folders) {
        if (folder.parent_id && folderIds.has(folder.parent_id) && !folderIds.has(folder.id)) {
          folderIds.add(folder.id);
          changed = true;
        }
      }
    }
    return collection.requests.filter((r) => folderIds.has(r.folder_id)).map((r) => r.id);
  };

  const toggleFolder = (folderId: string) => {
    const ids = requestIdsInFolder(folderId);
    if (ids.length === 0) return;
    const allSelected = ids.every((id) => selectedIds.includes(id));
    setSelectedIds(
      allSelected
        ? selectedIds.filter((id) => !ids.includes(id))
        : [...new Set([...selectedIds, ...ids])],
    );
  };

  return (
    <div className="h-full flex flex-col">
      <div className="row p-2 border-b border-edge gap-2">
        <strong>批量测试 Runner</strong>
        <span className="muted">共 {collection.requests.length} 个接口 · 已选 {selectedIds.length}</span>
        <div className="grow" />
        <select
          value={runConfig.mode.type}
          onChange={(e) => setRunConfig({
            ...runConfig,
            mode: e.target.value === "serial"
              ? { type: "serial" }
              : { type: "parallel", concurrency: runConfig.mode.type === "parallel" ? runConfig.mode.concurrency : 5 },
          })}
        >
          <option value="parallel">并发模式</option>
          <option value="serial">串行模式（传递变量）</option>
        </select>
        {runConfig.mode.type === "parallel" && (
          <label className="row">并发数
            <input
              className="w-16"
              type="number"
              min={1}
              value={runConfig.mode.concurrency}
              onChange={(e) => setRunConfig({
                ...runConfig,
                mode: { type: "parallel", concurrency: Number(e.target.value) },
              })}
            />
          </label>
        )}
        <label className="row">
          <input
            type="checkbox"
            checked={runConfig.stop_on_failure}
            onChange={(e) => setRunConfig({ ...runConfig, stop_on_failure: e.target.checked })}
          />遇错即停
        </label>
        <button className="btn-primary" onClick={() => void start()}><Play size={14} className="inline mr-1" />开始</button>
        <button
          className="btn-danger"
          disabled={!runId}
          onClick={async () => {
            if (!runId) return;
            try { await api.cancelTestRun(runId); toast("已发送取消指令", "info"); }
            catch (err) { toast(String(err), "error"); }
          }}
        ><Square size={13} className="inline mr-1" />中止</button>
        <button
          disabled={!failed}
          onClick={() => void start(results.filter((r) => !r.passed && !r.skipped).map((r) => r.request_id))}
        ><RotateCcw size={13} className="inline mr-1" />仅重跑失败项</button>
      </div>

      <div className="grid grid-cols-5 gap-2 p-2">
        <div className="kpi"><div className="kpi-label">总计</div><div className="kpi-value">{total}</div></div>
        <div className="kpi"><div className="kpi-label">通过</div><div className="kpi-value text-ok">{passed}</div></div>
        <div className="kpi"><div className="kpi-label">失败</div><div className="kpi-value text-bad">{failed}</div></div>
        <div className="kpi"><div className="kpi-label">跳过</div><div className="kpi-value muted">{skipped}</div></div>
        <div className="kpi">
          <div className="kpi-label">通过率 / 耗时</div>
          <div className="kpi-value">{passRate.toFixed(1)}%</div>
          <div className="h-1.5 my-1 rounded bg-panel2 overflow-hidden">
            <div className="h-full bg-ok transition-all" style={{ width: `${passRate}%` }} />
          </div>
          <div className="muted">{summary?.duration_ms ?? 0} ms</div>
        </div>
      </div>

      <div className="grow min-h-0 flex">
        <div className="w-72 border-r border-edge scroll p-2">
          <div className="muted mb-1">接口选择</div>
          {collection.folders.map((folder) => {
            const ids = requestIdsInFolder(folder.id);
            const checked = ids.length > 0 && ids.every((id) => selectedIds.includes(id));
            return (
              <label key={folder.id} className="tree-item row muted">
                <input type="checkbox" checked={checked} disabled={ids.length === 0} onChange={() => toggleFolder(folder.id)} />
                <span className="grow truncate">📁 {folder.name}</span>
                <span className="text-[10px]">{ids.length}</span>
              </label>
            );
          })}
          {collection.requests.map((item) => {
            const ir = fromStored(item);
            return (
              <label key={item.id} className="tree-item row">
                <input type="checkbox" checked={selectedIds.includes(item.id)} onChange={() => toggle(item.id)} />
                <span className={`method method-${ir.method}`}>{ir.method}</span>
                <span className="grow truncate">{ir.name}</span>
              </label>
            );
          })}
          {collection.requests.length === 0 && <div className="muted">集合为空，请先在调试器保存接口。</div>}
        </div>

        <div className="grow scroll">
          <table className="table">
            <thead>
              <tr>
                <th>名称</th><th>状态码</th><th>耗时</th><th>断言</th><th>结果</th><th>错误</th>
              </tr>
            </thead>
            <tbody>
              {results.map((item) => (
                <tr key={item.id} className="cursor-pointer" onClick={() => setDetail(item)}>
                  <td>{item.name}</td>
                  <td>{item.status || "-"}</td>
                  <td>{item.duration_ms} ms</td>
                  <td>{item.assertions.length ? `${item.assertions.filter((a) => a.passed).length}/${item.assertions.length}` : "-"}</td>
                  <td>
                    <span className={`badge ${item.skipped ? "badge-warn" : item.passed ? "badge-ok" : "badge-bad"}`}>
                      {item.skipped ? "SKIP" : item.passed ? "PASS" : "FAIL"}
                    </span>
                  </td>
                  <td className="truncate max-w-[320px] text-bad">{item.error ?? ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {results.length === 0 && <div className="muted p-4">执行后每条结果会实时刷新在此处。</div>}
        </div>
      </div>

      {detail && (
        <div className="absolute inset-y-0 right-0 w-[620px] bg-panel border-l border-edge shadow-2xl z-20 flex flex-col">
          <div className="row p-2 border-b border-edge">
            <strong className="grow truncate">{detail.name}</strong>
            <button onClick={() => setDetail(null)}><X size={14} /></button>
          </div>
          <div className="p-2 scroll grow">
            <div className="muted mb-2">实际请求</div>
            <pre className="mono whitespace-pre-wrap border border-edge rounded p-2">{[
              `${detail.request.method} ${detail.request.url}`,
              ...detail.request.headers.filter((h) => h.enabled).map((h) => `${h.key}: ${h.value}`),
              "",
              (() => {
                const body = detail.request.body;
                switch (body.type) {
                  case "Json": return body.data;
                  case "Raw": return body.data.content;
                  case "Binary": return body.data;
                  case "FormUrlEncoded":
                    return body.data.filter((i) => i.enabled).map((i) => `${i.key}=${i.value}`).join("&");
                  case "Multipart":
                    return body.data.filter((i) => i.enabled).map((i) => `${i.key}=${i.is_file ? `@${i.value}` : i.value}`).join("\n");
                  default: return "";
                }
              })(),
            ].join("\n")}</pre>
            <div className="muted mt-3 mb-2">失败断言</div>
            {detail.assertions.filter((a) => !a.passed).map((a) => (
              <div key={a.index} className="text-bad mono mb-1">#{a.index + 1} {a.message}</div>
            ))}
            <div className="muted mt-3 mb-2">实际响应</div>
            <CodeViewer value={detail.response.body} contentType={detail.response.content_type} height="340px" />
          </div>
        </div>
      )}
    </div>
  );
}
